//! Self-contained module: the last *verified* name of a device (WrtSense / wrt-home).
//!
//! The process that builds a snapshot is short-lived, so anything derived from the
//! current lease file or from a fresh neighbour entry is gone before the UI is
//! opened. This cache answers exactly one question: which name was last proven
//! for *this* device, on *this* segment, and how long ago. It is deliberately
//! narrow:
//!
//! * the key is the exact pair (validated LAN segment, normalized MAC). There is
//!   no fallback by IP address, by host name and never a wildcard;
//! * an entry is never transferred to another MAC or to another segment;
//! * an ambiguous device (two addresses, a duplicate row, a conflicting name)
//!   is not cached and, if already cached, is dropped;
//! * `wlan0`, `localhost`, placeholders (`*`, `-`, `?`) and empty names are not
//!   evidence of a name and are never learned;
//! * a miss is *not* an erasure: an owner override, a UCI reservation or an
//!   actual DHCP lease always wins, and the caller keeps showing them. The cache
//!   only fills the gap where the current snapshot has no name at all;
//! * nothing here touches owner edits (`labels.tsv`) or the "present" state.
//!
//! # One monotonic scale for the whole machine
//!
//! Every age in this module is measured on one scale: whole seconds of uptime
//! since boot ([`BootSecs`]). Neither of the two obvious alternatives works:
//!
//! * the wall clock can be stepped by NTP or by an operator, so a jump would
//!   make a stale name look fresh;
//! * `Instant` is monotonic but *per process*: two short-lived calls have two
//!   unrelated origins, so an age measured in one call says nothing in the next.
//!
//! Uptime since boot is both monotonic and shared by every process of the same
//! boot, so the interval between two calls is real elapsed time instead of a
//! hole. It also gives a free safety property: after a reboot the numbers start
//! again from zero, so anything stamped in the previous boot lies *in the future*
//! of the current one and is refused instead of trusted. Nothing here reads the
//! host clock on its own: every function takes the scale as an explicit
//! `BootSecs` argument, which is also how a test places time exactly (see
//! [`BootSecs::from_secs`] — no fake clock is needed, and no test depends on how
//! long the machine running it happens to be up).
//!
//! # Hand-off between calls without touching flash
//!
//! Each call lives for milliseconds, so the cache cannot survive in a static.
//! `save`/`load` move it as one plain-text document inside `std::env::temp_dir()`
//! (on OpenWrt `/tmp`, a tmpfs): RAM only, gone on reboot, never written to the
//! flash overlay, no configuration file, no paths, no network. The document is
//! created with mode 0600 through a temporary name and renamed into place, so a
//! reader sees the old document or the new one, never a torn mix. A reader
//! refuses anything that is not a regular, owner-only, owner-owned file under
//! the temp directory (no symlinks, no other uid, no group/other bits, nothing
//! over 64 KiB), and a broken line costs only that line.
//!
//! A row is `zone<TAB>mac<TAB>name<TAB>age_s<TAB>snap_s`, where `age_s` is the
//! age of the observation at the moment of the snapshot and `snap_s` is that
//! moment itself on the boot scale. Both halves are needed: `age_s` alone was
//! the bug — the reader could not know when the snapshot had been taken, so it
//! dated the observation at its own `now` and the name never grew older. The
//! reader reconstructs the observation as `snap_s - age_s` and adds the interval
//! since the snapshot, so the gap between the two processes is part of the age.
//! Re-saving does not move that reconstructed moment, and loading the same
//! document twice does not move it either: only new evidence does. A document
//! that does not start with the header of this format — in particular an older
//! one without `snap_s`, whose ages are anchored to a moment nobody can recover —
//! is refused as a whole, and a name older than `Policy::max_age` is dropped on
//! read. A safe caller therefore does `load` at the start of a call, `learn` from
//! the current snapshot, and `save` at the end; if the file is missing,
//! unreadable or rejected, the call simply starts with an empty cache.
//!
//! std only, no dependencies.
//!
//! Run tests: rustc --edition=2021 --test namecache.rs && ./namecache --nocapture
#![allow(dead_code)]

use std::collections::BTreeMap;
use std::fs::{self, OpenOptions};
use std::io::{self, Write};
use std::path::Path;

/// (zone, lowercase colon-separated MAC) -> verified name. A miss means "unknown",
/// never "deleted": the caller falls back to the live snapshot.
pub type Names = BTreeMap<(String, String), String>;

const HEADER: &str = "# wrtsense names v2: zone\tmac\tname\tage_s\tsnap_s";
const MAX_NAME: usize = 128; // bytes, same limit as the registry editor
const MAX_ZONE: usize = 15; // IFNAMSIZ - 1
const MAX_COLUMNS: usize = 5;
/// Names that are not names. Lowercased comparison, so "LOCALHOST" is covered too.
const PLACEHOLDERS: [&str; 4] = ["*", "-", "?", "localhost"];
/// Host names that say nothing about the device.
const NOISE: [&str; 2] = ["wlan0", "wlo1"];
/// Hard ceiling on the number of learned names, independent of the age bound.
const MAX_ENTRIES: usize = 512;
const MAX_AGE_CEIL: u64 = 7 * 24 * 3600;
/// Where the machine's monotonic scale is readable without privileges.
const UPTIME_FILE: &str = "/proc/uptime";

/// Whole seconds since boot: the one monotonic scale two short-lived calls can
/// share. It is never the wall clock, and it is never `Instant`, whose origin
/// belongs to a single process. A value is only ever compared with values from
/// the same boot; a moment stamped in an earlier boot is *larger* than the
/// current one, which is exactly how a stale document is detected.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct BootSecs(u64);

impl BootSecs {
    /// Test time and constants: the only way a caller invents a moment. Nothing
    /// in this module consults the host clock unless the caller asks it to.
    pub const fn from_secs(secs: u64) -> BootSecs {BootSecs(secs)}

    pub const fn as_secs(self) -> u64 {self.0}

    /// Whole seconds from `earlier` to `self`, or `None` when `self` is not
    /// later: the two numbers then belong to different boots (or the machine
    /// went back in time) and no age may be derived from that pair.
    pub fn since(self, earlier: BootSecs) -> Option<u64> {self.0.checked_sub(earlier.0)}

    /// Move the scale forward by `secs`. Saturating, so a caller cannot reach a
    /// moment in the past by arithmetic.
    pub fn plus(self, secs: u64) -> BootSecs {BootSecs(self.0.saturating_add(secs))}
}

/// This machine's uptime in whole seconds, rounded down: the scale every age in
/// this module lives on. `None` means the platform does not expose it, and the
/// caller must then skip the hand-off rather than guess a time base.
pub fn boot_secs_now() -> Option<BootSecs> {
    parse_uptime(&fs::read_to_string(UPTIME_FILE).ok()?)
}

/// Parse the first field of `/proc/uptime` (`"12345.67 98765.43\n"`). Separate
/// and pure, so a test can prove the parse without touching the host clock.
fn parse_uptime(text: &str) -> Option<BootSecs> {
    let field = text.split_whitespace().next()?;
    let (whole, frac) = field.split_once('.').unwrap_or((field, ""));
    let digits = |s: &str| s.bytes().all(|b| b.is_ascii_digit());
    if whole.is_empty() || !digits(whole) || !digits(frac) {return None;}
    whole.parse::<u64>().ok().map(BootSecs)
}

/// How long a name is worth repeating. Monotonic time only: a wall-clock jump
/// (NTP, a manual `date`) can make a stale name look fresh, so it is never used.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Policy {
    pub max_entries: usize,
    pub max_age: u64,   // seconds, ceiling on how long any name may be reused
    pub max_bytes: usize, // ceiling on the stored text of the whole cache
}

impl Default for Policy {
    fn default() -> Policy {
        Policy { max_entries: 64, max_age: 12 * 3600, max_bytes: 8 * 1024 }
    }
}

/// What the caller knows about one device right now. `ambiguous` means the
/// binding is not unique (two addresses, duplicate rows, conflicting names).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Evidence<'a> {
    pub zone: &'a str,
    pub mac: &'a str,
    pub name: &'a str,
    pub ambiguous: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct Entry {
    name: String,
    /// The moment the name was proven, on the boot scale.
    seen: BootSecs,
}

/// Bounded, TTL-limited map of last verified names. Entries are only added from
/// explicit evidence and only ever removed by age, capacity or eviction.
#[derive(Clone, Debug)]
pub struct Cache {
    policy: Policy,
    entries: BTreeMap<(String, String), Entry>,
    bytes: usize,
    evictions: u64,
}

impl Default for Cache {
    fn default() -> Cache {Cache::new(Policy::default())}
}

impl Cache {
    /// The policy is clamped, not rejected: a caller can never ask for more
    /// memory or a longer memory than the firmware is willing to keep.
    pub fn new(policy: Policy) -> Cache {
        let policy = Policy {
            max_entries: policy.max_entries.min(MAX_ENTRIES),
            max_age: policy.max_age.min(MAX_AGE_CEIL),
            max_bytes: policy.max_bytes.min(64 * 1024),
        };
        Cache { policy, entries: BTreeMap::new(), bytes: 0, evictions: 0 }
    }

    pub fn policy(&self) -> Policy {self.policy}
    pub fn len(&self) -> usize {self.entries.len()}
    pub fn is_empty(&self) -> bool {self.entries.is_empty()}
    pub fn bytes(&self) -> usize {self.bytes}
    /// Entries dropped because the cache was full: a visible hint that the
    /// memory bound is actually doing something.
    pub fn evictions(&self) -> u64 {self.evictions}

    /// Name for this exact segment and MAC, if it is still fresh. There is no
    /// second lookup by address or by any other key.
    pub fn get(&self, zone: &str, mac: &str, now: BootSecs) -> Option<&str> {
        let key = check_key(zone, mac).ok()?;
        let entry = self.entries.get(&key)?;
        if self.expired(entry, now) {return None;}
        Some(&entry.name)
    }

    /// Learn a name only from unambiguous, current evidence. Returns whether the
    /// cache changed. Anything rejected leaves the stored state untouched.
    pub fn learn(&mut self, ev: &Evidence<'_>, now: BootSecs) -> bool {
        if ev.ambiguous {return self.forget(ev.zone, ev.mac);}
        let Ok(key) = check_key(ev.zone, ev.mac) else {return false;};
        let Ok(name) = check_name(ev.name) else {return false;};
        // A live name is only worth remembering while it is a name: an empty or
        // placeholder value is silence, so an older verified name survives it.
        if !is_name(&name) {return false;}
        if let Some(old) = self.entries.get(&key) {
            if old.name == name {
                // Re-observing the same name refreshes its TTL.
                self.touch(&key, now);
                return true;
            }
            // A different name is a real change of evidence, not a drift of the
            // same one: replace it and restart the clock from this observation.
        }
        self.insert(key, name, now);
        self.enforce(now);
        true
    }

    /// All names that are still fresh, with ages, in stable key order.
    pub fn snapshot(&self, now: BootSecs) -> Names {
        let mut out = Names::new();
        for (key, entry) in &self.entries {
            if self.expired(entry, now) {continue;}
            out.insert(key.clone(), entry.name.clone());
        }
        out
    }

    /// Remove every expired entry (and their bytes). Called by `learn` too, so a
    /// long-running process does not accumulate expired rows.
    pub fn prune(&mut self, now: BootSecs) -> usize {
        let dead: Vec<_> = self.entries
            .iter()
            .filter(|(_, e)| self.expired(e, now))
            .map(|(k, _)| k.clone())
            .collect();
        for key in &dead {self.remove(key);}
        dead.len()
    }

    /// Drop one device. Explicit removal, or an ambiguity seen on the live side.
    pub fn forget(&mut self, zone: &str, mac: &str) -> bool {
        let Ok(key) = check_key(zone, mac) else {return false;};
        self.remove(&key).is_some()
    }

    pub fn clear(&mut self) {
        self.entries.clear();
        self.bytes = 0;
    }

    // --- hand-off form: plain text, in /tmp, never on flash -----------------

    /// Serialize the fresh entries as `zone<TAB>mac<TAB>name<TAB>age_s<TAB>snap_s`.
    /// Both fields travel: `age_s` relative to `now`, and `now` itself on the
    /// boot scale, so the next process can date the observation instead of
    /// dating it at its own start. The wall clock is never consulted.
    pub fn render(&self, now: BootSecs) -> String {
        let mut out = String::from(HEADER);
        out.push('\n');
        for ((zone, mac), entry) in &self.entries {
            if self.expired(entry, now) {continue;}
            let Some(age) = now.since(entry.seen) else {continue;};
            out.push_str(&format!("{zone}\t{mac}\t{}\t{age}\t{}\n", entry.name, now.as_secs()));
        }
        out
    }

    /// Read a hand-off document written by another call. The document is accepted
    /// only if its first non-empty line is the header of *this* format: an older
    /// one carries no snapshot time, so every age in it is anchored to a moment
    /// nobody can recover, and trusting those rows is exactly the bug this format
    /// fixes. After the header every line is validated on its own: one bad byte
    /// must not hide every other device, and a row whose reconstructed age is
    /// past `max_age`, whose snapshot is newer than this reader, or whose age is
    /// larger than its own snapshot time, is ignored rather than trusted. Returns
    /// the number of lines accepted.
    pub fn parse_and_load(&mut self, raw: &[u8], now: BootSecs) -> usize {
        let lines: Vec<&str> = raw
            .split(|b| *b == b'\n')
            .filter_map(|l| std::str::from_utf8(l).ok())
            .map(|l| l.strip_suffix('\r').unwrap_or(l))
            .filter(|l| !l.trim().is_empty())
            .collect();
        // No header, an older header, or somebody else's file: not ours, and not
        // one line of it is read.
        match lines.first() {
            Some(first) if *first == HEADER => {}
            _ => return 0,
        }
        let mut accepted = 0;
        for line in &lines[1..] {
            if line.starts_with('#') {continue;}
            let fields: Vec<&str> = line.split('\t').collect();
            if fields.len() != MAX_COLUMNS {continue;}
            let (Ok(key), Ok(name), Ok(age), Ok(snap)) = (
                check_key(fields[0], fields[1]),
                check_name(fields[2]),
                fields[3].trim().parse::<u64>(),
                fields[4].trim().parse::<u64>(),
            ) else {continue};
            if !is_name(&name) || age > self.policy.max_age {continue;}
            let snap = BootSecs::from_secs(snap);
            // A snapshot later than this reader's own uptime cannot come from this
            // boot: the machine has been rebooted since, and the numbers of the
            // previous boot mean nothing here.
            if now.since(snap).is_none() {continue;}
            // The observation happened `age` seconds before that snapshot, so the
            // snapshot time — not this reader's start — anchors the entry.
            let Some(seen_secs) = snap.since(BootSecs::from_secs(age)) else {continue;};
            let seen = BootSecs::from_secs(seen_secs);
            // The interval between the snapshot and this process counts too.
            let Some(age_now) = now.since(seen) else {continue;};
            if age_now > self.policy.max_age {continue;}
            self.insert(key, name, seen);
            accepted += 1;
        }
        self.enforce(now);
        accepted
    }

    // --- internals ---------------------------------------------------------

    fn expired(&self, entry: &Entry, now: BootSecs) -> bool {
        match now.since(entry.seen) {
            Some(age) => age > self.policy.max_age,
            // The observation is newer than this boot's clock: it belongs to a
            // previous boot and is not evidence of anything here.
            None => true,
        }
    }

    fn touch(&mut self, key: &(String, String), now: BootSecs) {
        if let Some(entry) = self.entries.get_mut(key) {entry.seen = now;}
    }

    fn insert(&mut self, key: (String, String), name: String, seen: BootSecs) {
        if let Some(old) = self.entries.get(&key) {self.bytes -= text_len(&key, old);}
        self.bytes += text_len(&key, &Entry { name: name.clone(), seen });
        self.entries.insert(key, Entry { name, seen });
    }

    fn remove(&mut self, key: &(String, String)) -> Option<Entry> {
        let entry = self.entries.remove(key)?;
        self.bytes -= text_len(key, &entry);
        Some(entry)
    }

    /// Two independent bounds: the entry count and the stored text. The oldest
    /// observation goes first, so recently verified names survive.
    fn enforce(&mut self, now: BootSecs) {
        self.prune(now);
        loop {
            let over_count = self.entries.len() > self.policy.max_entries;
            let over_bytes = self.bytes > self.policy.max_bytes;
            if !over_count && !over_bytes {break;}
            let victim = self.entries
                .iter()
                .min_by(|a, b| a.1.seen.cmp(&b.1.seen).then_with(|| a.0.cmp(b.0)))
                .map(|(k, _)| k.clone());
            match victim {
                Some(k) => {self.remove(&k); self.evictions += 1;}
                None => break,
            }
        }
    }
}

fn text_len(key: &(String, String), entry: &Entry) -> usize {
    key.0.len() + key.1.len() + entry.name.len()
}

fn invalid(msg: &str) -> io::Error {io::Error::new(io::ErrorKind::InvalidInput, msg)}

/// Segment name: ASCII, fits IFNAMSIZ, no separator that could forge a column.
fn check_zone(zone: &str) -> io::Result<String> {
    let zone = zone.trim();
    let ok = !zone.is_empty()
        && zone.len() <= MAX_ZONE
        && zone.as_bytes().first().is_some_and(u8::is_ascii_alphanumeric)
        && zone.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-' | b'.'));
    if !ok {return Err(invalid("некорректное имя сегмента"));}
    Ok(zone.to_owned())
}

/// Individual (unicast) MAC, normalized to lowercase colons. Multicast and the
/// all-zero placeholder are not device identities, so they can never be a key.
fn check_mac(mac: &str) -> io::Result<String> {
    let mac = mac.trim().replace('-', ":");
    let parts: Vec<&str> = mac.split(':').collect();
    let shaped = parts.len() == 6
        && parts.iter().all(|p| p.len() == 2 && p.bytes().all(|b| b.is_ascii_hexdigit()));
    if !shaped {return Err(invalid("некорректный MAC-адрес"));}
    let first = u8::from_str_radix(parts[0], 16).map_err(|_| invalid("некорректный MAC-адрес"))?;
    if first & 1 != 0 {return Err(invalid("MAC-адрес не является индивидуальным"));}
    if parts.iter().all(|p| *p == "00") {return Err(invalid("нулевой MAC-адрес"));}
    Ok(mac.to_ascii_lowercase())
}

/// UTF-8 without control characters, at most 128 bytes: a stored name can never
/// break the line format or smuggle a terminal escape into the UI.
fn check_name(name: &str) -> io::Result<String> {
    let name = name.trim();
    if name.len() > MAX_NAME {return Err(invalid("название длиннее 128 байт"));}
    if name.chars().any(char::is_control) {return Err(invalid("название содержит управляющие символы"));}
    Ok(name.to_owned())
}

/// A value is a name only if it says something about *this* device.
pub(crate) fn is_name(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    if name.is_empty() || PLACEHOLDERS.contains(&lower.as_str()) {return false;}
    if NOISE.contains(&lower.as_str()) {return false;}
    if lower.starts_with("localhost.") {return false;}
    true
}

fn check_key(zone: &str, mac: &str) -> io::Result<(String, String)> {
    Ok((check_zone(zone)?, check_mac(mac)?))
}

// --- /tmp hand-off ---------------------------------------------------------

/// A reader may not trust a document it did not write: ownership, type and mode
/// are checked before a single byte is read. A symlink, a directory or a file
/// owned by somebody else is refused instead of followed.
fn safe_to_read(path: &Path) -> io::Result<bool> {
    use std::os::unix::fs::MetadataExt;
    let meta = match fs::symlink_metadata(path) {
        Ok(m) => m,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(false),
        Err(e) => return Err(e),
    };
    if meta.file_type().is_symlink() || !meta.file_type().is_file() {return Ok(false);}
    if meta.uid() != unsafe {libc_geteuid()} {return Ok(false);}
    if meta.mode() & 0o077 != 0 {return Ok(false);}
    if meta.len() as usize > 64 * 1024 {return Ok(false);}
    Ok(true)
}

#[cfg(unix)]
extern "C" {fn geteuid() -> u32;}
#[cfg(unix)]
unsafe fn libc_geteuid() -> u32 {geteuid()}

/// Load a hand-off document from /tmp. `now` is this process's own uptime, from
/// [`boot_secs_now`]; a test may pass any moment it likes. A missing or rejected
/// file is an empty cache, never an error: a stale cache must not stop the UI
/// from rendering.
pub fn load(cache: &mut Cache, path: &Path, now: BootSecs) -> usize {
    if !matches!(safe_to_read(path), Ok(true)) {return 0;}
    match fs::read(path) {
        Ok(raw) => cache.parse_and_load(&raw, now),
        Err(_) => 0,
    }
}

/// Write the hand-off document owner-only into a temporary name, flush it and
/// rename it into place: a reader sees either the previous document or the new
/// one, never a half-written mix. `now` is this process's own uptime, from
/// [`boot_secs_now`]. The caller passes a path under /tmp; nothing in this module
/// ever writes to flash, and no directory is created.
pub fn save(cache: &Cache, path: &Path, now: BootSecs) -> io::Result<()> {
    // Flash is never a valid destination for a hint that /tmp can hold for free.
    ensure_tmp(path)?;
    let dir = path.parent().filter(|p| !p.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    let stem = path.file_name().ok_or_else(|| invalid("нет имени файла"))?
        .to_string_lossy().into_owned();
    let tmp = dir.join(format!(".{}.{}.tmp", stem, std::process::id()));
    let text = cache.render(now);
    let write = || -> io::Result<()> {
        let mut opts = OpenOptions::new();
        opts.write(true).create_new(true);
        #[cfg(unix)]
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

/// The hand-off document lives in the temp directory (tmpfs on OpenWrt) and
/// nowhere else: a name cache is a hint, and a hint must not wear out flash or
/// survive as stale state after a reboot.
fn ensure_tmp(path: &Path) -> io::Result<()> {
    let tmp = std::env::temp_dir();
    if !path.is_absolute() || !path.starts_with(&tmp) {
        return Err(invalid("кеш имён пишется только во временный каталог (/tmp)"));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;
    use std::sync::atomic::{AtomicU64, Ordering};

    static SEQ: AtomicU64 = AtomicU64::new(0);
    const LAN: &str = "br-lan";
    const MAC: &str = "02:00:00:00:00:01";

    /// Test time is explicit: a plain number of seconds since boot. No test reads
    /// the host clock, so none is flaky and none depends on how long the machine
    /// running the suite happens to have been up.
    fn now0() -> BootSecs {BootSecs::from_secs(1_000)}
    fn at(base: BootSecs, secs: u64) -> BootSecs {base.plus(secs)}
    fn ev<'a>(zone: &'a str, mac: &'a str, name: &'a str) -> Evidence<'a> {
        Evidence { zone, mac, name, ambiguous: false }
    }
    fn policy(max_age: u64) -> Policy {
        Policy { max_entries: 32, max_age, max_bytes: 8192 }
    }

    #[test]
    fn ttl_between_snapshots() {
        // The regression: a document written in one call and read in a call a day
        // later must not look fresh. The age now includes the interval between the
        // two processes, because the snapshot travels on the boot scale instead of
        // being an age anchored to nothing.
        let now = now0();
        let mut c = Cache::default();
        let mac = "02:00:00:00:00:01";
        assert!(c.learn(&ev("lan", mac, "Laptop"), now));
        let text = c.render(now);
        let later = at(now, 86400);
        let mut next = Cache::default();
        next.parse_and_load(text.as_bytes(), later);
        assert_eq!(next.get("lan", mac, later), None, "24 h later the name is gone");
        assert!(next.is_empty(), "the row was refused, not stored as fresh");
        // ... and the day-long gap does not turn into blanket distrust either: an
        // hour later, well inside the 12 h policy, the same document still answers.
        let soon = at(now, 3600);
        let mut other = Cache::default();
        assert_eq!(other.parse_and_load(text.as_bytes(), soon), 1);
        assert_eq!(other.get("lan", mac, soon), Some("Laptop"));
    }

    #[test]
    fn the_gap_between_processes_is_part_of_the_age() {
        // max_age 60: a name observed at t and saved at t must be gone 61 s later,
        // even though the writer itself contributed an age of zero.
        let base = now0();
        let mut writer = Cache::new(policy(60));
        writer.learn(&ev(LAN, MAC, "GPJ41"), base);
        let doc = writer.render(base);
        assert!(doc.contains(&format!("\t0\t{}\n", base.as_secs())), "doc: {doc:?}");
        for (gap, expected) in [(0u64, Some("GPJ41")), (59, Some("GPJ41")), (60, Some("GPJ41")),
                                (61, None), (3600, None)] {
            let when = at(base, gap);
            let mut reader = Cache::new(policy(60));
            let accepted = reader.parse_and_load(doc.as_bytes(), when);
            assert_eq!(reader.get(LAN, MAC, when), expected, "gap {gap}s");
            assert_eq!(accepted, usize::from(expected.is_some()), "gap {gap}s accepted rows");
        }
        // An age already accumulated before the save is added to the same gap.
        let mut writer = Cache::new(policy(60));
        writer.learn(&ev(LAN, MAC, "GPJ41"), base);
        let doc = writer.render(at(base, 20)); // age 20 at the snapshot
        let mut reader = Cache::new(policy(60));
        assert_eq!(reader.parse_and_load(doc.as_bytes(), at(base, 40)), 1, "age 40 <= 60");
        assert_eq!(reader.get(LAN, MAC, at(base, 40)), Some("GPJ41"));
        let mut reader = Cache::new(policy(60));
        assert_eq!(reader.parse_and_load(doc.as_bytes(), at(base, 60)), 1, "age 60 at the edge");
        let mut reader = Cache::new(policy(60));
        assert_eq!(reader.parse_and_load(doc.as_bytes(), at(base, 61)), 0, "age 61 > 60");
        assert!(reader.is_empty());
    }

    #[test]
    fn repeated_saves_never_extend_the_deadline() {
        let t = Tmp::new("resave");
        let p = t.path();
        let base = now0();
        let mut first = Cache::new(policy(60));
        first.learn(&ev(LAN, MAC, "GPJ41"), base);
        save(&first, &p, base).unwrap();
        // A second call loads the document, learns nothing new and saves again
        // later: the snapshot moves, the observation must not.
        let mut second = Cache::new(policy(60));
        assert_eq!(load(&mut second, &p, at(base, 40)), 1);
        assert!(!second.learn(&ev(LAN, MAC, "wlan0"), at(base, 40)), "noise teaches nothing");
        save(&second, &p, at(base, 40)).unwrap();
        let text = fs::read_to_string(&p).unwrap();
        assert_eq!(text.lines().nth(1).unwrap(),
            format!("{LAN}\t{MAC}\tGPJ41\t40\t{}", at(base, 40).as_secs()),
            "the re-save carries the age forward, it does not reset it");
        // The deadline is still the original observation at `base`.
        let mut third = Cache::new(policy(60));
        assert_eq!(load(&mut third, &p, at(base, 60)), 1, "the edge is still fresh");
        assert_eq!(third.get(LAN, MAC, at(base, 60)), Some("GPJ41"));
        let mut fourth = Cache::new(policy(60));
        assert_eq!(load(&mut fourth, &p, at(base, 61)), 0, "one second past the deadline");
        assert_eq!(fourth.get(LAN, MAC, at(base, 61)), None);
        // Ten re-saves in a row do not buy a single extra second either.
        let mut rolling = Cache::new(policy(60));
        let mut doc_time = base;
        for _ in 0..10 {
            rolling.clear();
            let mut c = Cache::new(policy(60));
            load(&mut c, &p, doc_time);
            save(&c, &p, doc_time).unwrap();
            doc_time = doc_time.plus(5);
        }
        let mut last = Cache::new(policy(60));
        assert_eq!(load(&mut last, &p, at(base, 61)), 0, "still the original deadline");
        assert!(last.is_empty());
    }

    #[test]
    fn an_older_document_format_is_refused_whole() {
        let base = now0();
        let mut c = Cache::new(policy(3600));
        // v1 rows carried an age with no snapshot time: the moment they belong to
        // is unrecoverable, so not one line of that document is trusted.
        let v1 = "# wrtsense names v1: zone\tmac\tname\tage_s\n\
                  br-lan\t02:00:00:00:00:01\tGPJ41\t0\n";
        assert_eq!(c.parse_and_load(v1.as_bytes(), base), 0, "v1 accepted");
        assert!(c.is_empty());
        // A v2 header with a v1-shaped row: the row is still refused.
        let mixed = format!("{HEADER}\nbr-lan\t02:00:00:00:00:01\tGPJ41\t0\n");
        assert_eq!(c.parse_and_load(mixed.as_bytes(), base), 0, "four columns accepted");
        // No header at all, or somebody else's file: not our document.
        let bare = format!("br-lan\t02:00:00:00:00:01\tGPJ41\t0\t{}\n", base.as_secs());
        assert_eq!(c.parse_and_load(bare.as_bytes(), base), 0, "headerless accepted");
        let foreign = format!("# some other file\n{HEADER}\nbr-lan\t02:00:00:00:00:01\tGPJ41\t0\t{}\n",
            base.as_secs());
        assert_eq!(c.parse_and_load(foreign.as_bytes(), base), 0, "foreign header accepted");
        assert!(c.is_empty());
        // The current format is accepted, and only the current one.
        let ok = format!("{HEADER}\nbr-lan\t02:00:00:00:00:01\tGPJ41\t0\t{}\n", base.as_secs());
        assert_eq!(c.parse_and_load(ok.as_bytes(), base), 1);
        assert_eq!(c.get(LAN, MAC, base), Some("GPJ41"));
    }

    #[test]
    fn a_document_from_a_previous_boot_is_not_trusted() {
        // The writer saw this machine at 5000 s of uptime; this reader is 30 s after
        // a reboot. The two numbers live on different scales, so the row is neither
        // fresh nor usable — it is simply not from this boot.
        let mut c = Cache::new(policy(3600));
        let doc = format!("{HEADER}\nbr-lan\t02:00:00:00:00:01\tGPJ41\t0\t5000\n");
        assert_eq!(c.parse_and_load(doc.as_bytes(), BootSecs::from_secs(30)), 0);
        assert!(c.is_empty());
        // The same rule inside one process: an observation "later than now" is not
        // fresh, it is foreign, and it is reaped instead of shown.
        let mut d = Cache::new(policy(3600));
        d.learn(&ev(LAN, MAC, "GPJ41"), BootSecs::from_secs(5000));
        assert_eq!(d.get(LAN, MAC, BootSecs::from_secs(30)), None);
        assert_eq!(d.prune(BootSecs::from_secs(30)), 1);
        assert!(d.is_empty());
    }

    #[test]
    fn uptime_is_parsed_in_whole_seconds() {
        assert_eq!(parse_uptime("12345.67 98765.43\n"), Some(BootSecs::from_secs(12345)));
        assert_eq!(parse_uptime("42\n"), Some(BootSecs::from_secs(42)));
        assert_eq!(parse_uptime("0.99 1.00"), Some(BootSecs::from_secs(0)));
        assert_eq!(parse_uptime(" 7.5"), Some(BootSecs::from_secs(7)));
        for bad in ["", "   ", "abc", "-1", "1.2.3", "12x", "12.x", ".5", "0x10",
                    "99999999999999999999999.0", "1e3"] {
            assert_eq!(parse_uptime(bad), None, "parsed {bad:?}");
        }
    }

    #[test]
    fn the_boot_scale_never_goes_backwards() {
        // The only place the real clock is touched. Everything else takes the
        // scale explicitly, so the suite is deterministic on any host.
        if let (Some(first), Some(second)) = (boot_secs_now(), boot_secs_now()) {
            assert!(second >= first, "uptime went backwards: {first:?} -> {second:?}");
            assert!(first.as_secs() < u32::MAX as u64, "not a plausible uptime: {first:?}");
        }
        // a platform without /proc/uptime simply skips the hand-off
    }

    #[test]
    fn the_scale_arithmetic_refuses_to_invent_a_past() {
        let t = BootSecs::from_secs(100);
        assert_eq!(t.since(t), Some(0));
        assert_eq!(at(t, 5).since(t), Some(5));
        assert_eq!(t.since(at(t, 5)), None, "no negative age, ever");
        assert_eq!(BootSecs::from_secs(u64::MAX).plus(10).as_secs(), u64::MAX);
    }

    /// Private scratch directory per test, removed on drop. Stands in for /tmp.
    struct Tmp(PathBuf);
    impl Tmp {
        fn new(tag: &str) -> Tmp {
            let n = SEQ.fetch_add(1, Ordering::SeqCst);
            let dir = std::env::temp_dir()
                .join(format!("wrtsense-names-{}-{}-{}", tag, std::process::id(), n));
            let _ = fs::remove_dir_all(&dir);
            fs::create_dir_all(&dir).unwrap();
            Tmp(dir)
        }
        fn path(&self) -> PathBuf {self.0.join("names.tsv")}
    }
    impl Drop for Tmp {
        fn drop(&mut self) {let _ = fs::remove_dir_all(&self.0);}
    }

    #[test]
    fn empty_until_told() {
        let c = Cache::default();
        let now = now0();
        assert!(c.is_empty());
        assert_eq!(c.get(LAN, MAC, now), None, "a cache invents nothing");
        assert_eq!(c.policy(), Policy::default());
    }

    #[test]
    fn remembers_only_what_was_verified() {
        let mut c = Cache::default();
        let now = now0();
        assert!(c.learn(&ev(LAN, MAC, "GPJ41"), now));
        assert_eq!(c.get(LAN, MAC, now), Some("GPJ41"));
        assert_eq!(c.len(), 1);
        assert!(c.bytes() >= "GPJ41".len());
    }

    #[test]
    fn key_is_the_exact_pair_never_an_address_or_a_wildcard() {
        let mut c = Cache::default();
        let now = now0();
        c.learn(&ev(LAN, MAC, "Принтер"), now);
        // another MAC, even with the same name and the same segment
        assert_eq!(c.get(LAN, "02:00:00:00:00:02", now), None);
        // the same MAC on another segment: never glued together
        assert_eq!(c.get("br-guest", MAC, now), None);
        assert_eq!(c.get("lan", MAC, now), None);
        // an address-shaped or wildcard-shaped "key" is not a key at all
        for fake in ["192.0.2.1", "*", "", "all", "02:00:00:00:00"] {
            assert_eq!(c.get(LAN, fake, now), None, "looked up {fake:?}");
            assert_eq!(c.get(fake, MAC, now), None, "looked up zone {fake:?}");
        }
        assert_eq!(c.len(), 1, "failed lookups add nothing");
    }

    #[test]
    fn mac_spellings_are_normalized_but_never_shared() {
        let mut c = Cache::default();
        let now = now0();
        assert!(c.learn(&ev(" br-lan ", "02-00-00-00-00-0A", "SM-X700"), now));
        assert_eq!(c.get(LAN, "02:00:00:00:00:0a", now), Some("SM-X700"));
        assert_eq!(c.get("br-lan", "02:00:00:00:00:0A", now), Some("SM-X700"));
        assert_eq!(c.len(), 1, "one device, one row");
        // a different unicast MAC stays a different device
        assert_eq!(c.get(LAN, "02:00:00:00:00:0b", now), None);
    }

    #[test]
    fn multicast_zero_and_garbled_addresses_are_not_identities() {
        let mut c = Cache::default();
        let now = now0();
        for mac in ["01:00:00:00:00:01", "33:33:00:00:00:01", "ff:ff:ff:ff:ff:fe",
            "00:00:00:00:00:00", "", "02:00:00:00:00", "2:0:0:0:0:1", "02:00:00:00:00:zz"] {
            assert!(!c.learn(&ev(LAN, mac, "Телефон"), now), "learned {mac:?}");
            assert_eq!(c.get(LAN, mac, now), None);
        }
        assert!(c.is_empty());
    }

    #[test]
    fn bad_segments_are_rejected() {
        let mut c = Cache::default();
        let now = now0();
        for zone in ["", "  ", "lan guest", "лан", "lan/../x", "br-lan\tx", "0123456789abcdef", "-lan"] {
            assert!(!c.learn(&ev(zone, MAC, "Телефон"), now), "learned zone {zone:?}");
        }
        assert!(c.is_empty());
    }

    #[test]
    fn placeholders_noise_and_empty_names_are_never_learned() {
        let mut c = Cache::default();
        let now = now0();
        for name in ["", "   ", "*", "-", "?", "localhost", "LOCALHOST", "localhost.", "wlan0",
            "WLAN0", "wlo1", "  wlan0  ", "a\tb", "a\nb", "a\u{7}b", "x\u{1b}[31my"] {
            assert!(!c.learn(&ev(LAN, MAC, &name), now), "learned {name:?}");
            assert_eq!(c.get(LAN, MAC, now), None);
        }
        assert!(c.is_empty());
        assert!(!c.learn(&ev(LAN, MAC, &"x".repeat(129)), now), "over-long name");
        assert!(c.learn(&ev(LAN, MAC, &"я".repeat(64)), now), "128 bytes is still a name");
    }

    #[test]
    fn an_unverified_value_does_not_erase_an_older_name() {
        let mut c = Cache::default();
        let now = now0();
        c.learn(&ev(LAN, MAC, "GPJ41"), now);
        // an empty or placeholder value is silence, not a new name
        for silence in ["", "  ", "*", "-", "?", "localhost", "wlan0"] {
            assert!(!c.learn(&ev(LAN, MAC, silence), at(now, 1)), "learned {silence:?}");
            assert_eq!(c.get(LAN, MAC, at(now, 1)), Some("GPJ41"), "erased by {silence:?}");
        }
    }

    #[test]
    fn ambiguity_drops_the_entry_and_never_restores_it() {
        let mut c = Cache::default();
        let now = now0();
        c.learn(&ev(LAN, MAC, "GPJ41"), now);
        // the live side now sees two addresses for this MAC: no restore
        assert!(c.learn(&Evidence { zone: LAN, mac: MAC, name: "GPJ41", ambiguous: true }, at(now, 5)));
        assert_eq!(c.get(LAN, MAC, at(now, 5)), None, "ambiguous binding is not a name source");
        assert!(c.is_empty());
        // and an ambiguous observation never teaches anything new
        assert!(!c.learn(&Evidence { zone: LAN, mac: MAC, name: "Другое", ambiguous: true }, at(now, 6)));
        assert!(c.is_empty());
    }

    #[test]
    fn ttl_follows_monotonic_time_only() {
        let mut c = Cache::new(policy(60));
        let now = now0();
        c.learn(&ev(LAN, MAC, "GPJ41"), now);
        assert_eq!(c.get(LAN, MAC, at(now, 0)), Some("GPJ41"));
        assert_eq!(c.get(LAN, MAC, at(now, 59)), Some("GPJ41"), "inside the window");
        assert_eq!(c.get(LAN, MAC, at(now, 60)), Some("GPJ41"), "the edge is still fresh");
        assert_eq!(c.get(LAN, MAC, at(now, 61)), None, "one second past it is gone");
    }

    #[test]
    fn re_observing_the_same_name_refreshes_its_ttl() {
        let mut c = Cache::new(policy(60));
        let now = now0();
        c.learn(&ev(LAN, MAC, "GPJ41"), now);
        c.learn(&ev(LAN, MAC, "GPJ41"), at(now, 50));
        assert_eq!(c.get(LAN, MAC, at(now, 100)), Some("GPJ41"), "refreshed at t=50");
        assert_eq!(c.get(LAN, MAC, at(now, 111)), None);
    }

    #[test]
    fn a_changed_name_restarts_the_clock() {
        let mut c = Cache::new(policy(60));
        let now = now0();
        c.learn(&ev(LAN, MAC, "Старое"), now);
        c.learn(&ev(LAN, MAC, "Новое"), at(now, 30));
        assert_eq!(c.get(LAN, MAC, at(now, 30)), Some("Новое"));
        assert_eq!(c.get(LAN, MAC, at(now, 90)), Some("Новое"), "age counted from t=30");
        assert_eq!(c.get(LAN, MAC, at(now, 91)), None);
    }

    #[test]
    fn expired_entries_cost_nothing() {
        let mut c = Cache::new(policy(60));
        let now = now0();
        c.learn(&ev(LAN, MAC, "GPJ41"), now);
        assert_eq!(c.prune(at(now, 0)), 0);
        assert_eq!(c.prune(at(now, 61)), 1, "the entry is reaped, not just hidden");
        assert_eq!(c.len(), 0);
        assert_eq!(c.bytes(), 0);
        assert!(c.snapshot(at(now, 61)).is_empty());
    }

    #[test]
    fn memory_is_bounded_by_entry_count() {
        let mut c = Cache::new(Policy { max_entries: 4, max_age: 3600, max_bytes: 4096 });
        let now = now0();
        for i in 0..4u32 {
            c.learn(&ev(LAN, &format!("02:00:00:00:00:{:02x}", i + 1), &format!("Dev{i}")), at(now, i as u64));
        }
        assert_eq!(c.len(), 4);
        assert_eq!(c.evictions(), 0);
        c.learn(&ev(LAN, "02:00:00:00:00:05", "Dev4"), at(now, 4));
        assert_eq!(c.len(), 4, "never more than the bound");
        assert_eq!(c.evictions(), 1, "the oldest observation went first");
        assert_eq!(c.get(LAN, "02:00:00:00:00:01", at(now, 4)), None, "oldest evicted");
        assert_eq!(c.get(LAN, "02:00:00:00:00:05", at(now, 4)), Some("Dev4"), "newest kept");
    }

    #[test]
    fn memory_is_bounded_by_stored_bytes() {
        // room for a couple of rows only
        let mut c = Cache::new(Policy { max_entries: MAX_ENTRIES, max_age: 3600, max_bytes: 120 });
        let now = now0();
        for i in 0..10u32 {
            c.learn(&ev(LAN, &format!("02:00:00:00:01:{:02x}", i + 1), &format!("Имя{}12345", i)), at(now, i as u64));
            assert!(c.bytes() <= 120, "byte bound held at step {i}: {}", c.bytes());
        }
        assert!(c.len() < 10, "the bound evicted rows: {}", c.len());
        assert!(c.evictions() > 0);
    }

    #[test]
    fn policy_cannot_be_raised_past_the_ceiling() {
        let c = Cache::new(Policy { max_entries: 999_999, max_age: 10 * 365 * 24 * 3600, max_bytes: 1 << 30 });
        assert_eq!(c.policy().max_entries, MAX_ENTRIES);
        assert_eq!(c.policy().max_age, MAX_AGE_CEIL);
        assert!(c.policy().max_bytes <= 64 * 1024);
    }

    #[test]
    fn snapshot_is_a_copy_and_skips_expired() {
        let mut c = Cache::new(policy(60));
        let now = now0();
        c.learn(&ev(LAN, MAC, "GPJ41"), now);
        c.learn(&ev("br-guest", "02:00:00:00:00:02", "Гость"), at(now, 10));
        let snap = c.snapshot(at(now, 20));
        assert_eq!(snap.len(), 2);
        assert_eq!(snap[&(LAN.to_string(), MAC.to_string())], "GPJ41");
        let later = c.snapshot(at(now, 61));
        assert_eq!(later.len(), 1, "the older row expired");
        assert_eq!(later[&("br-guest".to_string(), "02:00:00:00:00:02".to_string())], "Гость");
    }

    #[test]
    fn forget_removes_exactly_one_device() {
        let mut c = Cache::default();
        let now = now0();
        c.learn(&ev(LAN, MAC, "GPJ41"), now);
        c.learn(&ev(LAN, "02:00:00:00:00:02", "Принтер"), now);
        assert!(!c.forget(LAN, "02:00:00:00:00:03"), "unknown device is not an error");
        assert!(c.forget(LAN, MAC));
        assert_eq!(c.get(LAN, MAC, now), None);
        assert_eq!(c.get(LAN, "02:00:00:00:00:02", now), Some("Принтер"));
        c.clear();
        assert!(c.is_empty());
        assert_eq!(c.bytes(), 0);
    }

    #[test]
    fn handoff_document_round_trips_across_calls() {
        let t = Tmp::new("round");
        let p = t.path();
        let base = now0();
        {
            let mut first = Cache::new(policy(3600));
            first.learn(&ev(LAN, MAC, "GPJ41"), base);
            first.learn(&ev("br-guest", "02:00:00:00:00:02", "Гость"), at(base, 10));
            save(&first, &p, at(base, 20)).unwrap();
        }
        // a second short-lived call starts from an empty cache
        let mut second = Cache::new(policy(3600));
        assert!(second.is_empty());
        assert_eq!(load(&mut second, &p, at(base, 20)), 2);
        assert_eq!(second.get(LAN, MAC, at(base, 20)), Some("GPJ41"));
        assert_eq!(second.get("br-guest", "02:00:00:00:00:02", at(base, 20)), Some("Гость"));
        // the key is still exact after the hand-off
        assert_eq!(second.get("br-guest", MAC, at(base, 20)), None);
        // and the TTL keeps counting from the original observation
        assert_eq!(second.get(LAN, MAC, at(base, 3600)), Some("GPJ41"));
        assert_eq!(second.get(LAN, MAC, at(base, 3601)), None);
        // a third call, a day later, gets nothing at all from the same file
        let mut third = Cache::new(policy(3600));
        assert_eq!(load(&mut third, &p, at(base, 86400)), 0);
        assert!(third.is_empty());
        // loading the same document twice in one call is idempotent and does not
        // move the observation forward
        let mut fourth = Cache::new(policy(3600));
        assert_eq!(load(&mut fourth, &p, at(base, 30)), 2);
        assert_eq!(load(&mut fourth, &p, at(base, 30)), 2);
        assert_eq!(fourth.len(), 2, "a repeated load adds no rows");
        assert_eq!(fourth.get(LAN, MAC, at(base, 3600)), Some("GPJ41"));
    }

    #[test]
    fn handoff_document_is_plain_owner_only_and_replaced_atomically() {
        use std::os::unix::fs::PermissionsExt;
        let t = Tmp::new("mode");
        let p = t.path();
        let base = now0();
        let mut c = Cache::default();
        c.learn(&ev(LAN, MAC, "GPJ41"), base);
        save(&c, &p, base).unwrap();
        assert_eq!(fs::metadata(&p).unwrap().permissions().mode() & 0o777, 0o600);
        let text = fs::read_to_string(&p).unwrap();
        let lines: Vec<_> = text.lines().collect();
        assert_eq!(lines[0], HEADER);
        assert_eq!(lines[1], format!("{LAN}\t{MAC}\tGPJ41\t0\t{}", base.as_secs()),
            "the row carries both the age and the snapshot time");
        // a second save replaces the whole document, leaving no temporary file
        c.learn(&ev(LAN, "02:00:00:00:00:02", "Принтер"), at(base, 30));
        save(&c, &p, at(base, 30)).unwrap();
        assert_eq!(fs::read_to_string(&p).unwrap().lines().count(), 3);
        let leftovers: Vec<_> = fs::read_dir(&t.0).unwrap()
            .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
            .filter(|n| n.ends_with(".tmp")).collect();
        assert!(leftovers.is_empty(), "no temporary file left behind: {leftovers:?}");
    }

    #[test]
    fn a_missing_or_untrusted_document_is_an_empty_cache_not_an_error() {
        use std::os::unix::fs::PermissionsExt;
        let t = Tmp::new("untrusted");
        let p = t.path();
        let base = now0();
        let mut c = Cache::default();
        assert_eq!(load(&mut c, &p, base), 0, "nothing on disk yet");
        // a world-readable document is refused even though its one row is valid
        let good = format!("{HEADER}\nlan\t02:00:00:00:00:01\tX\t0\t{}\n", base.as_secs());
        fs::write(&p, &good).unwrap();
        fs::set_permissions(&p, fs::Permissions::from_mode(0o644)).unwrap();
        assert_eq!(load(&mut c, &p, base), 0);
        assert!(c.is_empty());
        // the very same bytes are accepted as soon as only the owner can read it
        fs::set_permissions(&p, fs::Permissions::from_mode(0o600)).unwrap();
        assert_eq!(load(&mut c, &p, base), 1);
        c.clear();
        // a symlink is refused, never followed
        let link = t.0.join("link.tsv");
        std::os::unix::fs::symlink(&p, &link).unwrap();
        assert_eq!(load(&mut c, &link, base), 0, "symlink followed");
        // a directory is refused
        let dir = t.0.join("names.tsv.d");
        fs::create_dir_all(&dir).unwrap();
        assert_eq!(load(&mut c, &dir, base), 0);
        // an over-long document is refused
        fs::write(&p, vec![b'x'; 70 * 1024]).unwrap();
        assert_eq!(load(&mut c, &p, base), 0);
        assert!(c.is_empty());
    }

    #[test]
    fn broken_lines_are_skipped_one_by_one() {
        let base = now0();
        let snap = base.as_secs();
        let future = at(base, 50).as_secs();
        let mut raw = Vec::new();
        raw.extend_from_slice(HEADER.as_bytes());
        raw.extend_from_slice(b"\n\n   \n# a comment\n");
        raw.extend_from_slice(format!("br-lan\t02:00:00:00:00:01\tGPJ41\t10\t{snap}\n").as_bytes());
        raw.extend_from_slice(format!("br-lan\t02:00:00:00:00:01\tGPJ42\t5\t{snap}\n").as_bytes()); // duplicate: last wins
        raw.extend_from_slice(b"br-lan\t02:00:00:00:00:02\n"); // too few fields
        raw.extend_from_slice(format!("br-lan\t01:00:00:00:00:03\tBad\t0\t{snap}\n").as_bytes()); // multicast
        raw.extend_from_slice(format!("lan guest\t02:00:00:00:00:04\tBad\t0\t{snap}\n").as_bytes()); // bad zone
        raw.extend_from_slice(format!("br-lan\t02:00:00:00:00:05\twlan0\t0\t{snap}\n").as_bytes()); // noise
        raw.extend_from_slice(format!("br-lan\t02:00:00:00:00:06\t\t0\t{snap}\n").as_bytes()); // nothing to remember
        raw.extend_from_slice(format!("br-lan\t02:00:00:00:00:07\tX\t99999\t{snap}\n").as_bytes()); // past the TTL
        raw.extend_from_slice(format!("br-lan\t02:00:00:00:00:08\tX\t-1\t{snap}\n").as_bytes()); // negative age
        raw.extend_from_slice(format!("br-lan\t02:00:00:00:00:09\tX\tabc\t{snap}\n").as_bytes()); // not a number
        raw.extend_from_slice(format!("br-lan\t02:00:00:00:00:0a\tGood\t7\t{snap}\textra\n").as_bytes()); // six fields
        raw.extend_from_slice(format!("br-lan\t02:00:00:00:00:0b\tBell\x07\t0\t{snap}\n").as_bytes()); // control char
        raw.extend_from_slice(b"br-lan\t02:00:00:00:00:0c\t\xff\xfe\t0\t1000\n"); // not UTF-8
        raw.extend_from_slice(format!("br-lan\t02:00:00:00:00:0d\tCRLF\t2\t{snap}\r\n").as_bytes()); // CRLF
        raw.extend_from_slice(format!("br-lan\t02:00:00:00:00:0e\tFuture\t0\t{future}\n").as_bytes()); // snapshot ahead of the reader
        // age larger than the snapshot time it claims to precede: impossible
        raw.extend_from_slice(format!("br-lan\t02:00:00:00:00:0f\tOlder\t{}\t{snap}\n", snap + 1).as_bytes());
        let mut c = Cache::new(policy(3600));
        let accepted = c.parse_and_load(&raw, base);
        assert_eq!(accepted, 3, "the header is not a row; three usable lines");
        assert_eq!(c.len(), 2, "the duplicate line is one device, not two");
        assert_eq!(c.get(LAN, MAC, base), Some("GPJ42"));
        assert_eq!(c.get(LAN, "02:00:00:00:00:0d", base), Some("CRLF"));
        assert_eq!(c.get(LAN, "02:00:00:00:00:05", base), None, "wlan0 was never learned");
        assert_eq!(c.get(LAN, "02:00:00:00:00:0e", base), None, "a snapshot from the future is another boot");
        assert_eq!(c.get(LAN, "02:00:00:00:00:0f", base), None, "an age reaching its own snapshot is not a moment");
    }

    #[test]
    fn handoff_document_is_never_written_outside_the_temp_directory() {
        // A path that is not under std::env::temp_dir() is refused before any
        // byte is written, and no directory is created on the way.
        let base = now0();
        let mut c = Cache::default();
        c.learn(&ev(LAN, MAC, "GPJ41"), base);
        for path in [
            Path::new("/etc/wrtsense/names.tsv"),
            Path::new("/overlay/upper/names.tsv"),
            Path::new("names.tsv"),
            Path::new("/tmp-not-really/names.tsv"),
        ] {
            let err = save(&c, path, base).unwrap_err();
            assert_eq!(err.kind(), io::ErrorKind::InvalidInput, "wrote {path:?}");
            assert!(!path.exists(), "created {path:?}");
        }
        // the accepted destination is the temp directory, and it stays the only one
        let t = Tmp::new("tmpdir");
        assert!(save(&c, &t.path(), base).is_ok());
        assert_eq!(load(&mut Cache::default(), &t.path(), base), 1);
    }

    #[test]
    fn handoff_never_makes_the_live_evidence_weaker() {
        // The full precedence rule the caller has to apply: an owner override, a UCI
        // reservation or a current DHCP lease always wins; the cache only fills a hole.
        fn visible(manual: &str, uci: &str, lease: &str, cache: &str) -> &'static str {
            if !manual.is_empty() {return "владелец";}
            if !uci.is_empty() {return "UCI";}
            if !lease.is_empty() {return "DHCP";}
            if !cache.is_empty() {return "кеш";}
            "нет"
        }
        let base = now0();
        let mut c = Cache::default();
        c.learn(&ev(LAN, MAC, "GPJ41"), base);
        let cached = c.get(LAN, MAC, base).unwrap_or_default();
        assert_eq!(visible("Мой", "Планшет", "SM-X700", cached), "владелец");
        assert_eq!(visible("", "Планшет", "SM-X700", cached), "UCI");
        assert_eq!(visible("", "", "SM-X700", cached), "DHCP");
        assert_eq!(visible("", "", "", cached), "кеш", "the cache fills the gap only");
        // with nothing cached, the same gap stays empty: no invented name
        let empty = Cache::default();
        assert_eq!(visible("", "", "", empty.get(LAN, MAC, base).unwrap_or_default()), "нет");
    }
}
