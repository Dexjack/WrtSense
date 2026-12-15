//! Local overrides for device names and icons (WrtSense / wrt-home).
//! Owner-edited labels only: never feed them back into identity, OS or access rules.
//! std only, no dependencies.
//!
//! Run tests: rustc --edition=2021 --test store.rs && ./store --nocapture
use std::collections::BTreeMap;
use std::fs::{self, File, OpenOptions};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

/// (zone, normalized mac) -> (name, icon id). Empty map means nothing is overridden yet.
pub type Labels = BTreeMap<(String, String), (String, String)>;

/// Icon ids from icons.tsv plus "unknown". Glyphs and free-form text are never stored.
pub const ICONS: [&str; 13] = ["phone", "tablet", "laptop", "computer", "tv", "box", "console",
    "watch", "printer", "camera", "router", "iot", "unknown"];
const HEADER: &str = "# wrtsense labels v1: zone\tmac\tname\ticon";
const MAX_NAME: usize = 128; // bytes, as in the registry editor
const MAX_ZONE: usize = 15; // IFNAMSIZ - 1

/// Read the overrides. A missing file is an empty set, never an error, so the
/// first run on a fresh box needs no setup. Lines that fail validation are skipped:
/// one bad byte must not hide every other device.
pub fn load(path: &Path) -> io::Result<Labels> {
    match fs::read(path) {
        Ok(raw) => Ok(parse(&raw)),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(Labels::new()),
        Err(e) => Err(e),
    }
}

/// Set or clear one device. Empty `name`/`icon` mean "no override" for that field;
/// both empty deletes the row. The whole read-modify-write runs under an exclusive
/// lock, and the file is replaced atomically, so a reader never sees a partial write.
pub fn update(path: &Path, zone: &str, mac: &str, name: &str, icon: &str) -> io::Result<()> {
    let key = (check_zone(zone)?, check_mac(mac)?);
    let value = (check_name(name)?, check_icon(icon)?);
    let _guard = lock::exclusive(path)?;
    let mut labels = load(path)?;
    let changed = if value.0.is_empty() && value.1.is_empty() {
        labels.remove(&key).is_some()
    } else {
        labels.insert(key, value.clone()).as_ref() != Some(&value)
    };
    if !changed {return Ok(());}
    persist(path, &labels)
}

fn invalid(msg: &str) -> io::Error {io::Error::new(io::ErrorKind::InvalidInput, msg)}

/// Interface name: ASCII, fits IFNAMSIZ, no separators that could forge a column.
fn check_zone(zone: &str) -> io::Result<String> {
    let zone = zone.trim();
    let ok = zone.len() <= MAX_ZONE
        && zone.as_bytes().first().is_some_and(u8::is_ascii_alphanumeric)
        && zone.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-' | b'.'));
    if !ok {return Err(invalid("некорректное имя интерфейса"));}
    Ok(zone.to_owned())
}

/// Individual (unicast) MAC, normalized to lowercase colons. Multicast and the
/// all-zero placeholder are not device identities.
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

/// UTF-8 without control characters, at most 128 bytes. Tabs and newlines are
/// control characters, so a stored name can never break the line format.
fn check_name(name: &str) -> io::Result<String> {
    let name = name.trim();
    if name.len() > MAX_NAME {return Err(invalid("название длиннее 128 байт"));}
    if name.chars().any(char::is_control) {return Err(invalid("название содержит управляющие символы"));}
    Ok(name.to_owned())
}

/// Only ids from icons.tsv (plus "unknown") are stored, never glyphs or free text.
fn check_icon(icon: &str) -> io::Result<String> {
    let icon = icon.trim();
    if icon.is_empty() {return Ok(String::new());}
    if !ICONS.contains(&icon) {return Err(invalid("неизвестная иконка"));}
    Ok(icon.to_owned())
}

fn lock_path(path: &Path) -> PathBuf {
    let mut name = path.file_name().unwrap_or("labels.tsv".as_ref()).to_os_string();
    name.push(".lock");
    path.with_file_name(name)
}

/// One `zone<TAB>mac<TAB>name<TAB>icon` line per device; comments and broken lines are ignored.
fn parse(raw: &[u8]) -> Labels {
    let mut labels = Labels::new();
    for line in raw.split(|b| *b == b'\n') {
        let Ok(line) = std::str::from_utf8(line) else {continue};
        let line = line.strip_suffix('\r').unwrap_or(line);
        if line.starts_with('#') || line.trim().is_empty() {continue;}
        let fields: Vec<&str> = line.split('\t').collect();
        let Ok([zone, mac, name, icon]) = <[&str; 4]>::try_from(fields.as_slice()) else {continue};
        let (Ok(zone), Ok(mac), Ok(name), Ok(icon)) =
            (check_zone(zone), check_mac(mac), check_name(name), check_icon(icon)) else {continue};
        if name.is_empty() && icon.is_empty() {continue;}
        labels.insert((zone, mac), (name, icon));
    }
    labels
}

fn render(labels: &Labels) -> String {
    let mut text = String::from(HEADER);
    text.push('\n');
    for ((zone, mac), (name, icon)) in labels {
        text.push_str(&format!("{zone}\t{mac}\t{name}\t{icon}\n"));
    }
    text
}

/// Write to a fresh owner-only file next to the target, flush it, then rename:
/// the target is either the old file or the new one, never a half-written mix.
fn persist(path: &Path, labels: &Labels) -> io::Result<()> {
    let dir = path.parent().filter(|p| !p.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    let stem = path.file_name().unwrap_or("labels.tsv".as_ref()).to_string_lossy().into_owned();
    let tmp = dir.join(format!(".{}.{}.{}.tmp", stem, std::process::id(), seq()));
    let text = render(labels);
    let write = || -> io::Result<()> {
        let mut file = owner_only(&tmp, true)?;
        file.write_all(text.as_bytes())?;
        file.sync_all()
    };
    if let Err(e) = write() {let _ = fs::remove_file(&tmp); return Err(e);}
    if let Err(e) = fs::rename(&tmp, path) {let _ = fs::remove_file(&tmp); return Err(e);}
    if let Ok(d) = File::open(dir) {let _ = d.sync_all();} // make the rename durable too
    Ok(())
}

/// `fresh` creates a new file and refuses to reuse an existing one; otherwise it
/// opens or creates. Either way the file is owner-only from the moment it exists.
fn owner_only(path: &Path, fresh: bool) -> io::Result<File> {
    let mut opts = OpenOptions::new();
    opts.write(true);
    if fresh {opts.create_new(true);} else {opts.create(true).read(true);}
    set_owner_only(&mut opts);
    opts.open(path)
}

#[cfg(unix)]
fn set_owner_only(opts: &mut OpenOptions) {
    use std::os::unix::fs::OpenOptionsExt;
    opts.mode(0o600);
}
#[cfg(not(unix))]
fn set_owner_only(_opts: &mut OpenOptions) {}

fn seq() -> u64 {
    static N: AtomicU64 = AtomicU64::new(0);
    N.fetch_add(1, Ordering::Relaxed)
}

/// The lock lives in `<store>.lock`, never in the store itself: the store is
/// replaced by rename, which would swap the inode out from under a waiter.
#[cfg(unix)]
mod lock {
    use super::*;
    use std::os::unix::io::AsRawFd;
    extern "C" {fn flock(fd: i32, operation: i32) -> i32;}
    const LOCK_EX: i32 = 2;
    const LOCK_UN: i32 = 8;

    /// flock is released on close or crash, and every open() gets its own file
    /// description, so threads inside one process serialize as well as processes.
    pub(super) struct Guard(File);
    impl Drop for Guard {
        fn drop(&mut self) {unsafe {flock(self.0.as_raw_fd(), LOCK_UN);}}
    }
    pub(super) fn exclusive(path: &Path) -> io::Result<Guard> {
        let file = owner_only(&lock_path(path), false)?;
        loop {
            if unsafe {flock(file.as_raw_fd(), LOCK_EX)} == 0 {return Ok(Guard(file));}
            let e = io::Error::last_os_error();
            if e.kind() != io::ErrorKind::Interrupted {return Err(e);}
        }
    }
}
#[cfg(not(unix))]
mod lock {
    use super::*;
    pub(super) struct Guard;
    pub(super) fn exclusive(_path: &Path) -> io::Result<Guard> {
        Err(io::Error::new(io::ErrorKind::Unsupported, "блокировка записей недоступна"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use std::io::ErrorKind;
    use std::sync::atomic::{AtomicU64, Ordering};

    static SEQ: AtomicU64 = AtomicU64::new(0);
    const LAN: &str = "lan";
    const MAC: &str = "02:01:02:03:04:05";

    /// Private scratch directory per test, removed on drop.
    struct Tmp(PathBuf);
    impl Tmp {
        fn new(tag: &str) -> Tmp {
            let n = SEQ.fetch_add(1, Ordering::SeqCst);
            let dir = std::env::temp_dir()
                .join(format!("wrsense-store-{}-{}-{}", tag, std::process::id(), n));
            let _ = fs::remove_dir_all(&dir);
            fs::create_dir_all(&dir).unwrap();
            Tmp(dir)
        }
        fn path(&self) -> PathBuf {self.0.join("labels.tsv")}
    }
    impl Drop for Tmp {
        fn drop(&mut self) {let _ = fs::remove_dir_all(&self.0);}
    }

    fn entry<'a>(labels: &'a Labels, zone: &str, mac: &str) -> &'a (String, String) {
        &labels[&(zone.to_string(), mac.to_string())]
    }

    #[test]
    fn saves_and_clears_one_override() {
        let t = Tmp::new("round");
        let p = t.path();
        assert!(load(&p).unwrap().is_empty(), "missing file is empty, not an error");
        update(&p, LAN, MAC, "  Анна  ", "phone").unwrap();
        assert_eq!(entry(&load(&p).unwrap(), LAN, MAC), &("Анна".into(), "phone".into()));
        assert_eq!(fs::read_to_string(&p).unwrap(),
            format!("{}\nlan\t02:01:02:03:04:05\tАнна\tphone\n", HEADER));

        // an icon alone overrides nothing, but a name alone keeps its icon
        update(&p, LAN, MAC, "Анна", "laptop").unwrap();
        assert_eq!(entry(&load(&p).unwrap(), LAN, MAC), &("Анна".into(), "laptop".into()));
        update(&p, LAN, MAC, "", "laptop").unwrap();
        assert_eq!(entry(&load(&p).unwrap(), LAN, MAC), &("".into(), "laptop".into()));

        // both empty removes the override entirely
        update(&p, LAN, MAC, "", "").unwrap();
        assert!(load(&p).unwrap().is_empty());
        update(&p, LAN, MAC, "", "").unwrap();
        assert!(load(&p).unwrap().is_empty(), "removing a missing override is not an error");

        // whitespace only means no override either
        update(&p, LAN, MAC, "   ", "").unwrap();
        assert!(load(&p).unwrap().is_empty());
        assert_eq!(fs::read_to_string(&p).unwrap(), format!("{}\n", HEADER));
    }

    #[test]
    fn keys_are_normalized_but_scoped() {
        let t = Tmp::new("norm");
        let p = t.path();
        update(&p, " lan ", "02-01-02-03-04-0A", "Box", "box").unwrap();
        assert_eq!(entry(&load(&p).unwrap(), "lan", "02:01:02:03:04:0a"),
            &("Box".into(), "box".into()));
        // a different spelling of the same device is one entry, not two
        update(&p, LAN, "02:01:02:03:04:0a", "TV", "tv").unwrap();
        assert_eq!(load(&p).unwrap().len(), 1);
        // the same MAC on another segment stays separate
        update(&p, "guest", "02:01:02:03:04:0a", "GuestTV", "tv").unwrap();
        let got = load(&p).unwrap();
        assert_eq!(got.len(), 2);
        assert_eq!(entry(&got, "lan", "02:01:02:03:04:0a").0, "TV");
        assert_eq!(entry(&got, "guest", "02:01:02:03:04:0a").0, "GuestTV");
    }

    #[test]
    fn rejects_invalid_input_without_touching_state() {
        let t = Tmp::new("bad");
        let p = t.path();
        update(&p, LAN, MAC, "Дом", "router").unwrap();
        for zone in ["", "  ", "lan guest", "лан", "lan/../x", "br-lan0\tx", "0123456789abcdef",
                     "-lan", ".lan"] {
            assert_eq!(update(&p, zone, MAC, "X", "tv").unwrap_err().kind(),
                ErrorKind::InvalidInput, "zone {zone:?}");
        }
        for mac in ["", "02:01:02:03:04", "02:01:02:03:04:05:06", "2:1:2:3:4:5", "02:01:02:03:04:zz",
                    "01:02:03:04:05:06", "33:33:00:00:00:01", "ff:ff:ff:ff:ff:fe",
                    "00:00:00:00:00:00", "02:01:02:03:04:05:"] {
            assert_eq!(update(&p, LAN, mac, "X", "tv").unwrap_err().kind(),
                ErrorKind::InvalidInput, "mac {mac:?}");
        }
        for name in [&"я".repeat(65)[..], "a\nb", "a\tb", "a\u{7}b", "a\u{1b}[31mb", "a\u{2028}b\u{0}"] {
            assert_eq!(update(&p, LAN, MAC, name, "tv").unwrap_err().kind(),
                ErrorKind::InvalidInput, "name {name:?}");
        }
        for icon in ["TV", "Phone", "phones", "📱", "телефон", "unknown-2", "git"] {
            assert_eq!(update(&p, LAN, MAC, "X", icon).unwrap_err().kind(),
                ErrorKind::InvalidInput, "icon {icon:?}");
        }
        let got = load(&p).unwrap();
        assert_eq!(got.len(), 1, "failed updates never change state");
        assert_eq!(entry(&got, LAN, MAC), &("Дом".into(), "router".into()));
        // a name of exactly 128 bytes is still accepted
        assert!(update(&p, LAN, MAC, &"я".repeat(64), "router").is_ok());
        // a missing directory is an error, not a panic
        let missing = t.0.join("nope").join("labels.tsv");
        assert_eq!(update(&missing, LAN, MAC, "X", "tv").unwrap_err().kind(), ErrorKind::NotFound);
        assert_eq!(load(&missing).unwrap().len(), 0);
    }

    #[test]
    fn accepts_every_listed_icon() {
        let t = Tmp::new("icons");
        let p = t.path();
        for (i, id) in ICONS.iter().enumerate() {
            let mac = format!("02:00:00:00:00:{:02x}", i + 1);
            update(&p, LAN, &mac, "X", id).unwrap();
            assert_eq!(entry(&load(&p).unwrap(), LAN, &mac).1, *id);
        }
        assert_eq!(load(&p).unwrap().len(), ICONS.len());
    }

    #[test]
    fn load_skips_broken_lines() {
        let t = Tmp::new("junk");
        let p = t.path();
        let mut raw = Vec::new();
        raw.extend_from_slice(HEADER.as_bytes());
        raw.extend_from_slice(b"\n\n   \n# a comment\n");
        raw.extend_from_slice(b"lan\t02:01:02:03:04:05\tAnna\tphone\n");
        raw.extend_from_slice(b"lan\t02:01:02:03:04:05\tAnna2\tlaptop\n"); // duplicate: last wins
        raw.extend_from_slice(b"lan\t02:01:02:03:04:05\n"); // too few fields
        raw.extend_from_slice(b"lan\t01:02:03:04:05:06\tBad\tphone\n"); // multicast
        raw.extend_from_slice(b"lan guest\t02:01:02:03:04:06\tBad\tphone\n"); // bad zone
        raw.extend_from_slice(b"lan\t02:01:02:03:04:07\tA\tglitter\n"); // unknown icon
        raw.extend_from_slice(b"lan\t02:01:02:03:04:08\t\t\n"); // nothing to override
        raw.extend_from_slice(b"lan\t02:01:02:03:04:09\tTab\there\tphone\n"); // five fields
        raw.extend_from_slice(b"lan\t02:01:02:03:04:0a\tBell\x07\tphone\n"); // control char
        raw.extend_from_slice(b"lan\t02:01:02:03:04:0b\t\xff\xfe\tphone\n"); // not UTF-8
        raw.extend_from_slice(b"lan\t02:01:02:03:04:0c\tGood\ttv\r\n"); // CRLF
        fs::write(&p, &raw).unwrap();
        let got = load(&p).unwrap();
        assert_eq!(got.len(), 2);
        assert_eq!(entry(&got, LAN, MAC).0, "Anna2");
        assert_eq!(entry(&got, LAN, MAC).1, "laptop");
        assert_eq!(entry(&got, LAN, "02:01:02:03:04:0c"), &("Good".into(), "tv".into()));
    }

    #[test]
    fn update_keeps_every_other_entry() {
        let t = Tmp::new("keep");
        let p = t.path();
        update(&p, "guest", "02:00:00:00:00:03", "Приставка", "box").unwrap();
        update(&p, "lan", "02:00:00:00:00:02", "", "watch").unwrap();
        update(&p, "lan", "02:00:00:00:00:01", "Ноутбук", "laptop").unwrap();
        let text = fs::read_to_string(&p).unwrap();
        assert_eq!(text.lines().collect::<Vec<_>>(), vec![
            HEADER,
            "guest\t02:00:00:00:00:03\tПриставка\tbox",
            "lan\t02:00:00:00:00:01\tНоутбук\tlaptop",
            "lan\t02:00:00:00:00:02\t\twatch",
        ], "entries are written in stable key order");
        update(&p, "lan", "02:00:00:00:00:01", "", "").unwrap();
        let got = load(&p).unwrap();
        assert_eq!(got.len(), 2);
        assert_eq!(entry(&got, "guest", "02:00:00:00:00:03").0, "Приставка");
        assert_eq!(entry(&got, "lan", "02:00:00:00:00:02").1, "watch");
    }

    #[test]
    fn invented_labels_survive_a_rewrite() {
        let t = Tmp::new("fwd");
        let p = t.path();
        fs::write(&p, format!("{}\nlan\t02:01:02:03:04:05\tOld\tphone\tnote\nlan\t02:01:02:03:04:06\tKeep\tcamera\n", HEADER)).unwrap();
        update(&p, LAN, "02:01:02:03:04:07", "Fresh", "tv").unwrap();
        let got = load(&p).unwrap();
        assert_eq!(got.len(), 2);
        assert_eq!(entry(&got, LAN, "02:01:02:03:04:06"), &("Keep".into(), "camera".into()));
        assert_eq!(entry(&got, LAN, "02:01:02:03:04:07"), &("Fresh".into(), "tv".into()));
    }

    #[test]
    fn identical_update_leaves_the_file_alone() {
        let t = Tmp::new("noop");
        let p = t.path();
        update(&p, LAN, MAC, "Дом", "router").unwrap();
        let before = fs::metadata(&p).unwrap().modified().unwrap();
        std::thread::sleep(std::time::Duration::from_millis(20));
        update(&p, LAN, MAC, "Дом", "router").unwrap();
        let after = fs::metadata(&p).unwrap();
        assert_eq!(before, after.modified().unwrap(), "no write when nothing changes");
    }

    #[cfg(unix)]
    #[test]
    fn persists_owner_only() {
        use std::os::unix::fs::PermissionsExt;
        let t = Tmp::new("mode");
        let p = t.path();
        update(&p, LAN, MAC, "Дом", "router").unwrap();
        assert_eq!(fs::metadata(&p).unwrap().permissions().mode() & 0o777, 0o600);
        fs::set_permissions(&p, fs::Permissions::from_mode(0o644)).unwrap();
        update(&p, LAN, MAC, "Дом", "tv").unwrap();
        assert_eq!(fs::metadata(&p).unwrap().permissions().mode() & 0o777, 0o600,
            "a rewrite tightens permissions again");
        assert_eq!(fs::metadata(lock_path(&p)).unwrap().permissions().mode() & 0o777, 0o600,
            "the lock file is owner only as well");
        let leftovers: Vec<_> = fs::read_dir(&t.0).unwrap().map(|e| e.unwrap().file_name()
            .to_string_lossy().into_owned()).filter(|n| n.ends_with(".tmp")).collect();
        assert!(leftovers.is_empty(), "no temporary file left behind: {leftovers:?}");
    }

    #[test]
    fn concurrent_updates_keep_every_entry() {
        let t = Tmp::new("race");
        let p = t.path();
        let mut hs = Vec::new();
        for i in 0..12u32 {
            let p = p.clone();
            hs.push(std::thread::spawn(move || {
                let mac = format!("02:00:00:00:01:{:02x}", i);
                for round in 0..4 {
                    let icon = if round % 2 == 0 {"phone"} else {"laptop"};
                    update(&p, "lan", &mac, &format!("Dev{i}"), icon).unwrap();
                    update(&p, "guest", &mac, &format!("Гость {i}"), "tv").unwrap();
                }
            }));
        }
        for h in hs {h.join().unwrap();}
        let got = load(&p).unwrap();
        assert_eq!(got.len(), 24, "no update is lost");
        for i in 0..12u32 {
            let mac = format!("02:00:00:00:01:{:02x}", i);
            assert_eq!(entry(&got, "lan", &mac), &(format!("Dev{i}"), "laptop".into()));
            assert_eq!(entry(&got, "guest", &mac), &(format!("Гость {i}"), "tv".into()));
        }
        let leftovers: Vec<_> = fs::read_dir(&t.0).unwrap().map(|e| e.unwrap().file_name()
            .to_string_lossy().into_owned()).filter(|n| n.ends_with(".tmp")).collect();
        assert!(leftovers.is_empty(), "no temporary file left behind: {leftovers:?}");
    }

    #[test]
    fn racing_writers_never_tear_the_file() {
        let t = Tmp::new("tear");
        let p = t.path();
        let mut hs = Vec::new();
        for i in 0..8u32 {
            let p = p.clone();
            hs.push(std::thread::spawn(move || {
                for _ in 0..8 {update(&p, "lan", MAC, &format!("N{i}"), "tv").unwrap();}
            }));
        }
        for h in hs {h.join().unwrap();}
        let raw = fs::read_to_string(&p).unwrap();
        let body: Vec<_> = raw.lines().filter(|l| !l.starts_with('#') && !l.trim().is_empty()).collect();
        assert_eq!(body.len(), 1, "one device, one line: {body:?}");
        let got = load(&p).unwrap();
        assert_eq!(entry(&got, "lan", MAC).1, "tv");
        assert!(entry(&got, "lan", MAC).0.starts_with('N'));
    }
}
