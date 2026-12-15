// SPDX-License-Identifier: MIT
//! Current Wi-Fi speed per associated client, from two consecutive samples.
//!
//! The collector already reads `hostapd.<bss>.get_clients` for the station list;
//! the same reply carries `clients.{mac}.{aid,bytes.rx,bytes.tx}`. Nothing new is
//! polled and nothing is stored outside RAM. A speed is a *difference* between
//! two samples, so this module keeps exactly one previous sample per device in a
//! single owner-only document inside the approved RAM directory, written through
//! a temporary name and renamed into place: no flash, no history, no wear.
//!
//! Counting rules, in the order they reject an interval:
//!
//! * both samples need the same BSS name and AID. A roam or changed AID
//!   invalidates the interval. This API has no association epoch and cannot
//!   detect a reconnect between samples that reuses the AID and counters;
//! * the sample time is whole seconds of uptime (`namecache::boot_secs_now`),
//!   shared by every short-lived process of this boot and monotonic. A gap of
//!   zero seconds, a gap longer than [`MAX_INTERVAL_SECS`] (a skipped worker
//!   round) and a time that went backwards (a reboot) are all refused;
//! * each byte counter must be non-decreasing. Both directions are computed
//!   independently, but one impossible direction means the sample as a whole is
//!   not trustworthy, so *both* speeds stay null rather than one being shown;
//! * a MAC reported by two eligible BSSes in one sample, a missing or garbled
//!   counter, or a duplicate row is not an identity this module will report on;
//!   such a row still occupies its identity slot, so the second row is never
//!   invisible;
//! * arithmetic is 128-bit and a result above [`MAX_BPS`] is refused, never
//!   clamped into a plausible-looking number. A real zero is a real answer.
//!
//! Perspective: the counters belong to the access point, so `tx` grows while the
//! device downloads and `rx` grows while it uploads. Both are bits per second of
//! the last interval, rounded down.
//!
//! std only, no dependencies. Run: rustc --edition=2021 --test traffic.rs -o /tmp/t && /tmp/t
#![allow(dead_code)]

use std::collections::BTreeMap;
use std::fs::{self, OpenOptions};
use std::io::{self, Write};
use std::path::Path;

/// Written by the collector into the snapshot work directory, next to `stations`.
pub const STAGING: &str = "traffic";
/// Baseline kept between two calls of the snapshot process, inside WRTSENSE_RAM.
pub const FILE: &str = "traffic.tsv";
const HEADER: &str = "# wrtsense traffic v1: zone\tmac\tbss\taid\trx\ttx\tt";
/// Two samples further apart than this are not one interval any more.
pub const MAX_INTERVAL_SECS: u64 = 30;
/// No Wi-Fi link carries more; a larger number is a bug or a damaged counter.
pub const MAX_BPS: u64 = 10_000_000_000;
const MAX_ENTRIES: usize = 512;
const MAX_STATE: u64 = 64 * 1024;
const MAX_STAGING: u64 = 256 * 1024;
const MAX_STAGING_LINES: usize = 2048;
const MAX_AID: u16 = 2007; // 802.11 association identifier ceiling

/// One access point's view of one associated client.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Sample {
    pub mac: String, // normalized lowercase, key of the staging row
    pub bss: String, // hostapd interface name
    pub aid: u16,
    pub rx: u64, // AP receive: device upload
    pub tx: u64, // AP transmit: device download
}

/// A stored sample and the moment it was taken, in whole seconds since boot.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Baseline {
    pub sample: Sample,
    pub t: u64,
}

/// (validated LAN segment, normalized MAC) -> previous sample. A miss means no
/// interval exists yet: the caller shows nothing rather than guessing.
pub type State = BTreeMap<(String, String), Baseline>;

/// The answer for one device, in bits per second and seconds of real time.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Reading {
    pub download: u64,
    pub upload: u64,
    pub interval: u64,
}

/// One snapshot's worth of work: what may be shown now, and what the next call
/// may compare against.
#[derive(Debug, Default)]
pub struct Pass {
    pub readings: BTreeMap<(String, String), Reading>,
    pub next: State,
}

fn invalid(what: &str) -> io::Error {io::Error::new(io::ErrorKind::InvalidInput, what)}

// --- values ---------------------------------------------------------------

/// Individual (unicast), non-zero MAC in lowercase colon form: the only kind of
/// address that is a device identity.
pub fn check_mac(mac: &str) -> Option<String> {
    let parts: Vec<&str> = mac.split(':').collect();
    if parts.len() != 6 || !parts.iter().all(|p| p.len() == 2 && p.bytes().all(|b| b.is_ascii_hexdigit())) {
        return None;
    }
    let first = u8::from_str_radix(parts[0], 16).ok()?;
    if first & 1 != 0 || parts.iter().all(|p| *p == "00") {return None;}
    Some(mac.to_ascii_lowercase())
}

/// A Linux interface name, so a staging or RAM row can never carry a separator,
/// a control character or an over-long string into the answer.
pub fn check_bss(bss: &str) -> Option<String> {
    let ok = !bss.is_empty() && bss.len() <= 15
        && bss.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'.' | b'-'))
        && bss.as_bytes()[0].is_ascii_alphanumeric();
    ok.then(|| bss.to_owned())
}

/// Decimal digits only: no sign, no space, no exponent, no empty field.
fn decimal(field: &str) -> Option<u64> {
    if field.is_empty() || field.len() > 20 || !field.bytes().all(|b| b.is_ascii_digit()) {return None;}
    field.parse::<u64>().ok()
}

fn check_aid(field: &str) -> Option<u16> {
    let aid = u16::try_from(decimal(field)?).ok()?;
    (1..=MAX_AID).contains(&aid).then_some(aid)
}

/// A zone is the segment name the rest of the snapshot already accepted.
pub fn check_zone(zone: &str) -> Option<String> {
    let ok = !zone.is_empty() && zone.len() <= 15
        && zone.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'.' | b'-'));
    ok.then(|| zone.to_owned())
}

// --- the collector's staging document -------------------------------------

/// `mac<TAB>bss<TAB>aid<TAB>rx<TAB>tx`, one row per eligible BSS per client.
///
/// A row is emitted even when its counters are missing or garbled, so the
/// identity is never silently absent: a MAC seen on two eligible BSSes stays
/// visible as two rows and suppresses the speed. The returned map holds one
/// entry per identity row; `Some` means exactly one row with usable counters,
/// `None` means the interval must not be reported for that MAC.
pub fn parse_staging(text: &str) -> BTreeMap<String, Option<Sample>> {
    let mut out: BTreeMap<String, Option<Sample>> = BTreeMap::new();
    for line in text.lines().take(MAX_STAGING_LINES) {
        if line.is_empty() {continue;}
        let fields: Vec<&str> = line.split('\t').collect();
        // Too short to carry an identity: nothing can be attributed to a device.
        if fields.len() < 5 {continue;}
        let Some(mac) = check_mac(fields[0]) else {continue;};
        // An identity with a garbled or extra column still occupies its slot, so
        // a second row for the same MAC can never be invisible.
        let sample = if fields.len() == 5 {
            match (check_bss(fields[1]), check_aid(fields[2]), decimal(fields[3]), decimal(fields[4])) {
                (Some(bss), Some(aid), Some(rx), Some(tx)) => Some(Sample { mac: mac.clone(), bss, aid, rx, tx }),
                _ => None,
            }
        } else {None};
        // A second row for one MAC is a conflict: neither row may be trusted.
        out.entry(mac).and_modify(|slot| *slot = None).or_insert(sample);
    }
    out
}

/// Read the staging document of one snapshot. `None` means the collector did
/// not produce a usable sample. A normal refresh then clears the baseline.
pub fn staging(root: &Path) -> Option<BTreeMap<String, Option<Sample>>> {
    let path = root.join(STAGING);
    let meta = fs::symlink_metadata(&path).ok()?;
    if !meta.file_type().is_file() || meta.len() > MAX_STAGING {return None;}
    let text=fs::read_to_string(path).ok()?;
    if text.lines().take(MAX_STAGING_LINES+1).count()>MAX_STAGING_LINES {return None;}
    Some(parse_staging(&text))
}

// --- the RAM baseline -----------------------------------------------------

pub fn render(state: &State) -> String {
    let mut out = String::from(HEADER);
    out.push('\n');
    for ((zone, mac), entry) in state {
        let s = &entry.sample;
        out.push_str(&format!("{zone}\t{mac}\t{}\t{}\t{}\t{}\t{}\n", s.bss, s.aid, s.rx, s.tx, entry.t));
    }
    out
}

/// Strict and all-or-nothing: this is a document we wrote ourselves into RAM, so
/// a wrong header, a damaged row, a duplicate MAC or an over-long document means
/// the baseline is not trustworthy. An empty state is then the only safe answer,
/// costing one interval instead of inventing a speed.
pub fn parse_state(raw: &[u8]) -> State {
    let mut state = State::new();
    if raw.len() as u64 > MAX_STATE {return state;}
    let Ok(text) = std::str::from_utf8(raw) else {return state};
    let mut lines = text.lines();
    if lines.next() != Some(HEADER) {return state;}
    for line in lines {
        if line.is_empty() {continue;}
        if state.len() >= MAX_ENTRIES {return State::new();}
        let fields: Vec<&str> = line.split('\t').collect();
        let [zone, mac, bss, aid, rx, tx, t] = fields.as_slice() else {return State::new();};
        let (Some(zone), Some(mac), Some(bss), Some(aid), Some(rx), Some(tx), Some(t)) =
            (check_zone(zone), check_mac(mac), check_bss(bss), check_aid(aid), decimal(rx), decimal(tx), decimal(t))
            else {return State::new();};
        let sample = Sample { mac: mac.clone(), bss, aid, rx, tx };
        if state.insert((zone, mac), Baseline { sample, t }).is_some() {return State::new();}
    }
    state
}

/// A reader refuses anything that is not a plain, owner-only, owner-owned file
/// of a sane size: a symlink, a directory, another uid or a group/other bit is
/// declined instead of followed.
fn safe_to_read(path: &Path) -> bool {
    use std::os::unix::fs::MetadataExt;
    let Ok(meta) = fs::symlink_metadata(path) else {return false};
    if meta.file_type().is_symlink() || !meta.file_type().is_file() {return false;}
    if meta.uid() != unsafe {geteuid()} {return false;}
    if meta.mode() & 0o077 != 0 {return false;}
    meta.len() <= MAX_STATE
}

#[cfg(unix)]
extern "C" {fn geteuid() -> u32;}

/// Load the baseline. A missing, refused or rejected document is an empty
/// baseline, never an error: the list must render without speeds.
pub fn load(path: &Path) -> State {
    if !safe_to_read(path) {return State::new();}
    match fs::read(path) {
        Ok(raw) => parse_state(&raw),
        Err(_) => State::new(),
    }
}

/// Write the baseline owner-only into a temporary name, flush it and rename it
/// into place. Nothing here creates a directory or writes outside /tmp.
pub fn save(state: &State, path: &Path) -> io::Result<()> {
    if !path.is_absolute() || !path.starts_with(std::env::temp_dir()) {
        return Err(invalid("baseline writes only into the RAM directory"));
    }
    let dir = path.parent().filter(|p| !p.as_os_str().is_empty()).unwrap_or_else(|| Path::new("."));
    let stem = path.file_name().ok_or_else(|| invalid("no baseline name"))?.to_string_lossy().into_owned();
    let tmp = dir.join(format!(".{}.{}.tmp", stem, std::process::id()));
    let text = render(state);
    if text.len() as u64 > MAX_STATE {return Err(invalid("baseline is too large"));}
    let write = || -> io::Result<()> {
        let mut opts = OpenOptions::new();
        opts.write(true).create_new(true);
        {
            use std::os::unix::fs::OpenOptionsExt;
            opts.mode(0o600);
        }
        let mut file = opts.open(&tmp)?;
        file.write_all(text.as_bytes())?;
        file.sync_all()
    };
    if let Err(e) = write() {let _ = fs::remove_file(&tmp); return Err(e);}
    if let Err(e) = fs::rename(&tmp, path) {let _ = fs::remove_file(&tmp); return Err(e);}
    Ok(())
}

// --- the interval ---------------------------------------------------------

/// Bits per second from a byte difference and a real elapsed time, in 128-bit
/// arithmetic. A result above [`MAX_BPS`] is refused, not clamped.
fn bits(bytes: u64, secs: u64) -> Option<u64> {
    if secs == 0 {return None;}
    let bps = u128::from(bytes).checked_mul(8)? / u128::from(secs);
    if bps > u128::from(MAX_BPS) {return None;}
    u64::try_from(bps).ok()
}

/// The speed of one device over one interval, or `None` when the two samples do
/// not describe a comparable interval.
pub fn rate(prev: &Baseline, cur: &Sample, now: u64) -> Option<Reading> {
    if prev.sample.bss != cur.bss || prev.sample.aid != cur.aid {return None;}
    let interval = now.checked_sub(prev.t).filter(|d| (1..=MAX_INTERVAL_SECS).contains(d))?;
    // Both directions are computed separately, but one impossible direction
    // spoils the sample: never show a speed derived from a broken pair.
    let upload = bits(cur.rx.checked_sub(prev.sample.rx)?, interval)?;
    let download = bits(cur.tx.checked_sub(prev.sample.tx)?, interval)?;
    Some(Reading { download, upload, interval })
}

/// Compare one sample with the stored baseline and build the next baseline.
pub fn pass(zone: &str, staged: &BTreeMap<String, Option<Sample>>, prev: &State, now: u64) -> Pass {
    let mut out = Pass::default();
    for (mac, slot) in staged {
        // Two rows for one MAC, or a missing/garbled counter: no speed now, and
        // no baseline for the next interval either.
        let Some(sample) = slot else {continue;};
        let key = (zone.to_owned(), mac.clone());
        if let Some(old) = prev.get(&key) {
            if let Some(reading) = rate(old, sample, now) {out.readings.insert(key.clone(), reading);}
        }
        if out.next.len() < MAX_ENTRIES {out.next.insert(key, Baseline { sample: sample.clone(), t: now });}
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::MetadataExt;
    use std::sync::atomic::{AtomicU64, Ordering};

    const LAN: &str = "br-lan";
    const MAC: &str = "02:00:00:00:00:01";
    const BSS: &str = "phy0-ap0";
    static SEQ: AtomicU64 = AtomicU64::new(0);

    fn sample(rx: u64, tx: u64) -> Sample {
        Sample { mac: MAC.into(), bss: BSS.into(), aid: 1, rx, tx }
    }
    fn baseline(rx: u64, tx: u64, t: u64) -> Baseline {Baseline { sample: sample(rx, tx), t }}
    fn temp(name: &str) -> std::path::PathBuf {
        let n = SEQ.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!("wrtsense-traffic-{}-{}-{}", std::process::id(), name, n));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir(&dir).unwrap();
        dir
    }

    #[test]
    fn unequal_counters_over_real_elapsed_time() {
        // 2000 bytes uploaded and 6000 downloaded during four real seconds.
        let r = rate(&baseline(1_000, 2_000, 100), &sample(3_000, 8_000), 104).unwrap();
        assert_eq!(r, Reading { download: 12_000, upload: 4_000, interval: 4 });
        // The AP counters are independent: one may move while the other does not.
        let r = rate(&baseline(0, 0, 100), &sample(1_000, 0), 101).unwrap();
        assert_eq!((r.download, r.upload), (0, 8_000));
        let r = rate(&baseline(0, 0, 100), &sample(0, 1_000), 101).unwrap();
        assert_eq!((r.download, r.upload), (8_000, 0));
        // Rounding is down, never up into a faster link.
        let r = rate(&baseline(0, 0, 100), &sample(1, 1), 103).unwrap();
        assert_eq!((r.download, r.upload, r.interval), (2, 2, 3));
    }

    #[test]
    fn a_real_zero_is_a_rate() {
        let r = rate(&baseline(500, 900, 100), &sample(500, 900), 110).unwrap();
        assert_eq!(r, Reading { download: 0, upload: 0, interval: 10 });
    }

    #[test]
    fn a_counter_reset_invalidates_the_whole_interval() {
        // Only the transmit counter went backwards; neither speed is shown.
        assert_eq!(rate(&baseline(1_000, 9_000, 100), &sample(2_000, 100), 110), None);
        assert_eq!(rate(&baseline(9_000, 1_000, 100), &sample(100, 2_000), 110), None);
        assert_eq!(rate(&baseline(1_000, 2_000, 100), &sample(1_000, 2_000), 110).is_some(), true);
    }

    #[test]
    fn a_new_association_is_not_an_interval() {
        let mut other = sample(3_000, 8_000);
        other.bss = "phy1-ap0".into();
        assert_eq!(rate(&baseline(1_000, 2_000, 100), &other, 104), None);
        let mut other = sample(3_000, 8_000);
        other.aid = 2;
        assert_eq!(rate(&baseline(1_000, 2_000, 100), &other, 104), None);
    }

    #[test]
    fn the_gap_must_be_positive_and_short() {
        let prev = baseline(0, 0, 100);
        assert_eq!(rate(&prev, &sample(100, 100), 100), None, "zero seconds");
        assert_eq!(rate(&prev, &sample(100, 100), 99), None, "time went backwards");
        assert_eq!(rate(&prev, &sample(100, 100), 0), None, "previous boot");
        assert!(rate(&prev, &sample(100, 100), 130).is_some(), "30 s is one interval");
        assert_eq!(rate(&prev, &sample(100, 100), 131), None, "31 s is a gap");
    }

    #[test]
    fn an_absurd_rate_is_refused_not_clamped() {
        let prev = baseline(0, 0, 100);
        // Exactly at the ceiling is still reported.
        let top = baseline(0, 0, 100);
        let at = sample(MAX_BPS / 8, MAX_BPS / 8);
        let r = rate(&top, &at, 101).unwrap();
        assert_eq!((r.download, r.upload), (MAX_BPS, MAX_BPS));
        // One byte more per second passes the ceiling and is refused entirely.
        let over = sample(MAX_BPS / 8 + 1, MAX_BPS / 8);
        assert_eq!(rate(&prev, &over, 101), None);
        // A 64-bit counter difference is widened before the multiplication, so a
        // huge delta is judged on its real size instead of wrapping into a small
        // number. It is above the ceiling, so nothing is reported.
        let near = baseline(0, 0, 100);
        let huge = sample(u64::MAX, u64::MAX);
        assert_eq!(rate(&near, &huge, 101), None);
        // A long interval may not be used to hide an impossible burst.
        let burst = sample(1 << 40, 1 << 40);
        assert_eq!(rate(&prev, &burst, 130), None);
    }

    #[test]
    fn duplicate_rows_suppress_the_speed_without_hiding_identity() {
        let text = format!("{MAC}\t{BSS}\t1\t1000\t2000\n{MAC}\tphy1-ap0\t2\t1000\t2000\n");
        let staged = parse_staging(&text);
        assert_eq!(staged.len(), 1, "the identity must stay visible");
        assert_eq!(staged.get(MAC), Some(&None));
        // Missing or garbled slots keep the row, and therefore the conflict.
        for bad in ["", "x", "-1", "1e9", " 5", "5 ", "5\t6", "18446744073709551616"] {
            let one = parse_staging(&format!("{MAC}\t{BSS}\t1\t{bad}\t2000\n"));
            assert_eq!(one.get(MAC), Some(&None), "accepted rx {bad:?}");
            let one = parse_staging(&format!("{MAC}\t{BSS}\t1\t1000\t{bad}\n"));
            assert_eq!(one.get(MAC), Some(&None), "accepted tx {bad:?}");
        }
        let good = parse_staging(&format!("{MAC}\t{BSS}\t1\t1000\t2000\n"));
        assert_eq!(good.get(MAC), Some(&Some(sample(1_000, 2_000))));
        // An unauthorized client on a second BSS still occupies its slot.
        let mixed = parse_staging(&format!("{MAC}\t{BSS}\t1\t1000\t2000\n{MAC}\tphy1-ap0\t\t\t\n"));
        assert_eq!(mixed.get(MAC), Some(&None));
    }

    #[test]
    fn staging_rows_are_validated_strictly() {
        // A row that cannot name a device at all is dropped: a shape shorter than
        // five columns, a multicast/zero/garbled MAC, or an empty line.
        for line in ["", " ", "02:00:00:00:00:01", "02:00:00:00:00:01\tphy0-ap0\t1\t1",
                     "03:00:00:00:00:01\tphy0-ap0\t1\t1\t1", "00:00:00:00:00:00\tphy0-ap0\t1\t1\t1",
                     "02:00:00:00:00:0\tphy0-ap0\t1\t1\t1", "zz:00:00:00:00:01\tphy0-ap0\t1\t1\t1"] {
            assert!(parse_staging(&format!("{line}\n")).is_empty(), "accepted {line:?}");
        }
        // A valid identity with an unusable slot keeps the identity and refuses
        // the counters: it can still collide with a second row for that MAC.
        for line in [format!("{MAC}\tphy0 ap0\t1\t1\t1"),
                     format!("{MAC}\t{}\t1\t1\t1", "x".repeat(16)),
                     format!("{MAC}\t-{BSS}\t1\t1\t1"),
                     format!("{MAC}\t\t1\t1\t1"),
                     format!("{MAC}\t{BSS}\t0\t1\t1"),
                     format!("{MAC}\t{BSS}\t2008\t1\t1"),
                     format!("{MAC}\t{BSS}\t\t\t"),
                     format!("{MAC}\t{BSS}\t1\t1\t1\textra")] {
            assert_eq!(parse_staging(&format!("{line}\n")).get(MAC), Some(&None), "accepted {line:?}");
        }
        // Upper case hex is normalized, so a mixed-case duplicate is caught.
        let staged = parse_staging(&format!("02:00:00:00:00:0A\t{BSS}\t1\t1\t1\n02:00:00:00:00:0a\t{BSS}\t1\t2\t2\n"));
        assert_eq!(staged.len(), 1);
        assert_eq!(staged.get("02:00:00:00:00:0a"), Some(&None));
        // Counters are accepted up to the full 64-bit range.
        let staged = parse_staging(&format!("{MAC}\t{BSS}\t2007\t{}\t{}\n", u64::MAX, u64::MAX));
        assert_eq!(staged.get(MAC), Some(&Some(Sample { rx: u64::MAX, tx: u64::MAX, aid: 2007, ..sample(0, 0) })));
    }

    #[test]
    fn state_round_trip_and_strict_parse() {
        let mut state = State::new();
        state.insert((LAN.into(), MAC.into()), Baseline { sample: sample(5, 7), t: 1234 });
        let text = render(&state);
        assert!(text.starts_with(HEADER));
        assert_eq!(parse_state(text.as_bytes()), state);
        assert_eq!(parse_state(render(&State::new()).as_bytes()), State::new());

        let good = format!("{}\n", text.lines().nth(1).unwrap());
        for bad in [
            String::new(),
            format!("{text}br-lan\t{MAC}\t{BSS}\t1\t0\t0\t1\n"),
            format!("# wrtsense names v2: zone\tmac\tname\tage_s\tsnap_s\n{good}"),
            format!("{HEADER}\nbr-lan\t{MAC}\t{BSS}\t1\t0\t0\n"),
            format!("{HEADER}\nbr-lan\t03:00:00:00:00:01\t{BSS}\t1\t0\t0\t1\n"),
            format!("{HEADER}\nbr-lan\t{MAC}\tbad name\t1\t0\t0\t1\n"),
            format!("{HEADER}\nbr-lan\t{MAC}\t{BSS}\t0\t0\t0\t1\n"),
            format!("{HEADER}\nbr-lan\t{MAC}\t{BSS}\t1\t-1\t0\t1\n"),
            format!("{HEADER}\nbr-lan\t{MAC}\t{BSS}\t1\t0\t0\tx\n"),
            format!("{HEADER}\nbr-lan\t{MAC}\t{BSS}\t1\t0\t0\t1\t1\n"),
            format!("{HEADER}\n\t{MAC}\t{BSS}\t1\t0\t0\t1\n"),
        ] {
            assert_eq!(parse_state(bad.as_bytes()), State::new(), "accepted {bad:?}");
        }
        // One damaged row spoils the document, not just that row.
        let damaged = format!("{HEADER}\nbr-lan\t{MAC}\t{BSS}\t1\t0\t0\t5\nbr-lan\t02:00:00:00:00:02\t{BSS}\tx\t0\t0\t5\n");
        assert_eq!(parse_state(damaged.as_bytes()), State::new());
        // Too many rows and an over-long document are refused as a whole.
        let mut many = String::from(HEADER);
        for i in 0..=(MAX_ENTRIES as u32) {
            many.push_str(&format!("\nbr-lan\t02:00:00:00:{:02x}:00:{:02x}\t{BSS}\t1\t0\t0\t5", i / 256, i % 256));
        }
        assert_eq!(parse_state(many.as_bytes()), State::new());
        let long = format!("{HEADER}\n{}", "x".repeat(MAX_STATE as usize));
        assert_eq!(parse_state(long.as_bytes()), State::new());
        assert_eq!(parse_state(&[0xff, 0xfe, 0x00]), State::new());
    }

    #[test]
    fn the_document_lives_only_in_ram_and_is_owner_only() {
        let dir = temp("save");
        let path = dir.join(FILE);
        let mut state = State::new();
        state.insert((LAN.into(), MAC.into()), baseline_entry());
        save(&state, &path).unwrap();
        let meta = fs::symlink_metadata(&path).unwrap();
        assert_eq!(meta.mode() & 0o777, 0o600);
        assert!(meta.is_file());
        assert_eq!(load(&path), state);
        // A second write replaces the document atomically and leaves no temp file.
        save(&State::new(), &path).unwrap();
        assert_eq!(load(&path), State::new());
        assert_eq!(fs::read_dir(&dir).unwrap().count(), 1);
        // Group or other permissions, a symlink and a garbage file are refused.
        let mut open = OpenOptions::new();
        open.write(true).truncate(true);
        {
            use std::os::unix::fs::OpenOptionsExt;
            open.mode(0o644);
        }
        open.open(&path).unwrap().write_all(render(&state).as_bytes()).unwrap();
        fs::set_permissions(&path, std::os::unix::fs::PermissionsExt::from_mode(0o644)).unwrap();
        assert_eq!(load(&path), State::new(), "group-readable baseline accepted");
        let link = dir.join("link.tsv");
        std::os::unix::fs::symlink(&path, &link).unwrap();
        assert_eq!(load(&link), State::new());
        fs::write(&path, b"garbage").unwrap();
        assert_eq!(load(&path), State::new());
        assert_eq!(load(&dir.join("missing.tsv")), State::new());
        // Saving outside the RAM directory is refused before any file appears.
        let outside = std::path::Path::new("/etc/wrtsense-traffic-should-not-exist.tsv");
        assert!(save(&state, outside).is_err());
        assert!(!outside.exists());
        let _ = fs::remove_dir_all(&dir);
    }

    fn baseline_entry() -> Baseline {
        Baseline { sample: sample(5, 7), t: 1234 }
    }

    #[test]
    fn pass_keeps_a_baseline_and_forgets_the_absent() {
        let mut staged = parse_staging(&format!("{MAC}\t{BSS}\t1\t1000\t2000\n02:00:00:00:00:02\t{BSS}\t1\t5\t5\n"));
        let first = pass(LAN, &staged, &State::new(), 100);
        assert!(first.readings.is_empty(), "no interval yet");
        assert_eq!(first.next.len(), 2);
        let second = pass(LAN, &parse_staging(&format!("{MAC}\t{BSS}\t1\t3000\t8000\n")), &first.next, 104);
        assert_eq!(second.readings.get(&(LAN.into(), MAC.into())),
            Some(&Reading { download: 12_000, upload: 4_000, interval: 4 }));
        assert_eq!(second.next.len(), 1, "the absent device is forgotten");
        // A conflict or a garbled row neither reports nor becomes a baseline.
        let conflict = parse_staging(&format!("{MAC}\t{BSS}\t1\t4000\t9000\n{MAC}\tphy1-ap0\t1\t4000\t9000\n"));
        let third = pass(LAN, &conflict, &second.next, 108);
        assert!(third.readings.is_empty());
        assert!(third.next.is_empty());
        // Another segment never inherits this baseline.
        let other = pass("br-guest", &staged, &second.next, 108);
        assert!(other.readings.is_empty());
        // After a reboot the stored moments lie in the future: no speed.
        let reboot = pass(LAN, &parse_staging(&format!("{MAC}\t{BSS}\t1\t5000\t9000\n")), &second.next, 3);
        assert!(reboot.readings.is_empty());
        assert_eq!(reboot.next.len(), 1, "the new boot is a fresh baseline");
        staged.clear();
    }
}
