// SPDX-License-Identifier: MIT
// Offline mDNS prototype for names and icon hints. No sockets, no listener, no
// DNS wire format: the caller passes already parsed records, the verified
// address/MAC bindings of one LAN segment, and `now` in seconds.
//
// Contract:
//   * A/AAAA on a single-label ".local" host name may supply a device name.
//   * PTR/SRV only ever supply a separate icon hint; a service instance name
//     ("Living Room TV._airplay._tcp.local") is never a host name.
//   * Evidence is bound to a device only through one fresh, unambiguous
//     address/MAC pair in the same segment, answered by that address itself.
//   * PTR and SRV are both keyed by the address that answered them: an icon
//     needs a pointer confirmed by that same, bound address, never by a
//     bystander that merely repeats the instance name.
//   * TTL 0 is a goodbye, TTL is an expiry, ambiguities and proxies are refused.
use std::collections::BTreeMap;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Data<'a> {
    Addr(&'a str),                              // A / AAAA rdata
    Name(&'a str),                              // PTR target
    Srv { port: u16, target: &'a str },         // SRV target and port
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct Record<'a> {
    pub zone: &'a str,      // verified segment the answer was received on
    pub name: &'a str,      // owner name, trailing root dot optional
    pub data: Data<'a>,
    pub ttl: u32,           // seconds; 0 means "withdraw this answer"
    pub seen: u64,          // when it was received, seconds
    pub responder: &'a str, // source address of the answer, empty if unknown
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct Binding<'a> {
    pub zone: &'a str,
    pub mac: &'a str,
    pub ip: &'a str,
    pub fresh: bool,        // fresh neighbour evidence, not a stale row
    pub ambiguous: bool,    // the core already refused to key this row
}

// Both fields stay None unless the evidence survives every check above.
#[derive(Default, Debug, PartialEq, Eq)]
pub(crate) struct Hint {
    pub hostname: Option<String>,
    pub icon: Option<&'static str>,
}

// A single trailing root dot is not part of the name; the rest of the name is
// compared case-insensitively, so one record has exactly one spelling.
fn norm(raw: &str) -> String {
    let t = raw.trim();
    t.strip_suffix('.').unwrap_or(t).to_lowercase()
}
fn text_ok(s: &str) -> bool { !s.is_empty() && s.len() <= 128 && !s.chars().any(char::is_control) }
// One host label: letters and digits with inner hyphens only. This rejects
// "_" service labels, spaces, control characters and empty labels.
fn label_ok(l: &str) -> bool {
    !l.is_empty() && l.len() <= 63 && !l.starts_with('-') && !l.ends_with('-')
        && l.chars().all(|c| c.is_alphanumeric() || c == '-')
}
fn service_ok(l: &str) -> bool {
    l.len() > 1 && l.len() <= 32 && l.starts_with('_')
        && l[1..].bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
}
fn proto_ok(l: &str) -> bool { matches!(l, "_tcp" | "_udp") }
enum Name { Host(String), Service { instance: Option<String>, service: String }, Other }
// The only shape that may name a device is "host.local". Anything with a
// service label is a service, and everything else is not ours.
fn classify(raw: &str) -> Name {
    let low = norm(raw);
    let labels: Vec<&str> = low.split('.').collect();
    if labels.iter().any(|l| l.is_empty()) || labels.last() != Some(&"local") { return Name::Other }
    match labels.as_slice() {
        [host, "local"] if label_ok(host) => Name::Host((*host).to_owned()),
        [svc, proto, "local"] if service_ok(svc) && proto_ok(proto) =>
            Name::Service { instance: None, service: (*svc).to_owned() },
        [inst, svc, proto, "local"] if !inst.starts_with('_') && text_ok(inst) && inst.len() <= 63
            && service_ok(svc) && proto_ok(proto) =>
            Name::Service { instance: Some((*inst).to_owned()), service: (*svc).to_owned() },
        _ => Name::Other,
    }
}
// Unspecified, multicast, loopback and broadcast addresses are never a device.
fn addr_ok(raw: &str) -> Option<std::net::IpAddr> {
    let a: std::net::IpAddr = raw.trim().parse().ok()?;
    if a.is_unspecified() || a.is_multicast() || a.is_loopback() { return None }
    if let std::net::IpAddr::V4(v) = a { if v.is_broadcast() { return None } }
    Some(a)
}
// Same limit as Registry::key: six hex pairs, not all zero, not multicast.
fn mac_key(raw: &str) -> Option<String> {
    let mac = raw.trim().to_ascii_lowercase();
    let parts: Vec<&str> = mac.split(':').collect();
    if parts.len() != 6 { return None }
    if !parts.iter().all(|p| p.len() == 2 && p.bytes().all(|c| c.is_ascii_hexdigit())) { return None }
    if parts.iter().all(|p| *p == "00") { return None }
    if u8::from_str_radix(parts[0], 16).ok()? & 1 != 0 { return None }
    Some(mac)
}
// Icon ids come from icons.tsv. Unknown and protocol-only families stay neutral:
// this is a class hint, never an identity and never an OS.
fn icon_id(service: &str) -> Option<&'static str> {
    match service {
        "_ipp" | "_ipps" | "_printer" | "_pdl-datastream" => Some("printer"),
        "_hap" | "_esphomelib" => Some("iot"),
        _ => None,
    }
}
// Latest announcement wins; TTL 0 withdraws everything seen at or before it.
#[derive(Clone, Copy, Default)]
struct Life { seen: u64, ttl: u32, dead: Option<u64> }
impl Life {
    fn live(&self, now: u64) -> bool {
        self.dead.is_none_or(|d| d < self.seen)
            && now >= self.seen && now < self.seen.saturating_add(self.ttl as u64)
    }
}
fn observe<K: Ord>(map: &mut BTreeMap<K, Life>, key: K, seen: u64, ttl: u32) {
    let e = map.entry(key).or_default();
    if ttl == 0 {
        e.dead = Some(e.dead.map_or(seen, |d| d.max(seen)));
        return;
    }
    if seen >= e.seen { e.seen = seen; e.ttl = ttl; }
}

pub(crate) fn derive(records: &[Record], bindings: &[Binding], now: u64)
    -> BTreeMap<(String, String), Hint> {
    // Bindings: one fresh, unambiguous address/MAC pair per segment. A MAC
    // mentioned on another segment is contested and never receives a hint.
    let mut mac_zones = BTreeMap::<String, std::collections::BTreeSet<String>>::new();
    let mut by_ip = BTreeMap::<(String, String), std::collections::BTreeSet<String>>::new();
    for b in bindings {
        let zone = b.zone.trim();
        let Some(mac) = mac_key(b.mac) else { continue };
        if text_ok(zone) { mac_zones.entry(mac.clone()).or_default().insert(zone.to_owned()); }
        if zone.is_empty() || !text_ok(zone) || b.ambiguous || !b.fresh { continue }
        let Some(ip) = addr_ok(b.ip) else { continue };
        by_ip.entry((zone.to_owned(), ip.to_string())).or_default().insert(mac);
    }
    // (segment, address) -> the one MAC that owns it.
    let mut owner = BTreeMap::<(String, String), String>::new();
    for ((zone, ip), macs) in &by_ip {
        if macs.len() != 1 { continue }
        let mac = macs.iter().next().unwrap();
        if mac_zones.get(mac).is_none_or(|z| z.len() != 1 || !z.contains(zone)) { continue }
        owner.insert((zone.clone(), ip.clone()), mac.clone());
    }
    // Host names: A/AAAA answers that the bound address gave for itself.
    let mut names = BTreeMap::<(String, String, String), Life>::new(); // (zone, host, ip)
    for r in records {
        let zone = r.zone.trim();
        if zone.is_empty() || !text_ok(zone) || r.seen > now { continue }
        let Some(responder) = addr_ok(r.responder) else { continue };
        let Data::Addr(raw) = r.data else { continue };
        let Name::Host(host) = classify(r.name) else { continue };
        let Some(ip) = addr_ok(raw) else { continue };
        // An answer about another address came from a proxy or a reflector.
        if responder != ip { continue }
        observe(&mut names, (zone.to_owned(), host, ip.to_string()), r.seen, r.ttl);
    }
    // PTR confirms an advertised service instance; it never names a device.
    // It is keyed by the answering address: a pointer repeated by an address
    // that is not a fresh, unambiguous owner of itself proves nothing, and its
    // goodbye cannot withdraw an instance confirmed by another address.
    let mut ptrs = BTreeMap::<(String, String, String), Life>::new(); // (zone, instance, responder)
    for r in records {
        let zone = r.zone.trim();
        if zone.is_empty() || !text_ok(zone) || r.seen > now { continue }
        let Some(responder) = addr_ok(r.responder) else { continue };
        let from = responder.to_string();
        if !owner.contains_key(&(zone.to_owned(), from.clone())) { continue }
        let Data::Name(raw) = r.data else { continue };
        let (Name::Service { service, .. }, Name::Service { instance: Some(_), service: target, .. })
            = (classify(r.name), classify(raw)) else { continue };
        if service != target { continue }
        observe(&mut ptrs, (zone.to_owned(), norm(raw), from), r.seen, r.ttl);
    }
    // SRV links an instance to a host name. The answer must come from that host,
    // and it stays bound to the address that answered it.
    let mut srvs = BTreeMap::<(String, String, String, String), Life>::new(); // (zone, instance, target host, responder)
    for r in records {
        let zone = r.zone.trim();
        if zone.is_empty() || !text_ok(zone) || r.seen > now { continue }
        let Some(responder) = addr_ok(r.responder) else { continue };
        let from = responder.to_string();
        let Data::Srv { target, .. } = r.data else { continue };
        let Name::Service { instance: Some(_), .. } = classify(r.name) else { continue };
        let Name::Host(host) = classify(target) else { continue };
        let sender = names.iter().any(|((z, h, ip), life)| z == zone && h == &host
            && life.live(now) && ip == &from);
        if !sender { continue }
        observe(&mut srvs, (zone.to_owned(), norm(r.name), host, from), r.seen, r.ttl);
    }
    // Alive host names per address, and alive addresses per host name.
    let mut by_addr = BTreeMap::<(String, String), std::collections::BTreeSet<String>>::new();
    let mut by_host = BTreeMap::<(String, String), std::collections::BTreeSet<String>>::new();
    for ((zone, host, ip), life) in &names {
        if !life.live(now) { continue }
        by_addr.entry((zone.clone(), ip.clone())).or_default().insert(host.clone());
        by_host.entry((zone.clone(), host.clone())).or_default().insert(ip.clone());
    }
    // A device name: the bound address has one name and that name one device.
    let mut candidates = BTreeMap::<(String, String), std::collections::BTreeSet<String>>::new();
    let mut claimed = BTreeMap::<(String, String), std::collections::BTreeSet<(String, String)>>::new();
    for ((zone, ip), mac) in &owner {
        let Some(hosts) = by_addr.get(&(zone.clone(), ip.clone())) else { continue };
        if hosts.len() != 1 { continue }
        let host = hosts.iter().next().unwrap();
        candidates.entry((zone.clone(), mac.clone())).or_default().insert(host.clone());
        claimed.entry((zone.clone(), host.clone())).or_default().insert((zone.clone(), mac.clone()));
    }
    // An icon: a confirmed instance whose target is the same single device. The
    // pointer and the service record must be answered by the same address, and
    // that address must be an alive A/AAAA address of the target host with a
    // fresh binding of its own.
    let mut icons = BTreeMap::<(String, String), std::collections::BTreeSet<&'static str>>::new();
    for ((zone, inst, host, from), life) in &srvs {
        if !life.live(now) { continue }
        if !ptrs.get(&(zone.clone(), inst.clone(), from.clone())).is_some_and(|p| p.live(now)) {
            continue
        }
        let Name::Service { service, .. } = classify(inst) else { continue };
        let Some(id) = icon_id(&service) else { continue };
        let Some(ips) = by_host.get(&(zone.clone(), host.clone())) else { continue };
        if !ips.contains(from) { continue }
        let mut device: Option<&String> = None;
        let mut ok = !ips.is_empty()
            && owner.contains_key(&(zone.clone(), from.clone()));
        for ip in ips {
            match owner.get(&(zone.clone(), ip.clone())) {
                Some(mac) if device.is_none_or(|d| d == mac) => device = Some(mac),
                _ => { ok = false; break }
            }
        }
        if !ok { continue }
        if let Some(mac) = device { icons.entry((zone.clone(), mac.clone())).or_default().insert(id); }
    }
    // One name, one icon; conflicts and empty hints are dropped.
    let mut out = BTreeMap::new();
    let keys: std::collections::BTreeSet<(String, String)> =
        candidates.keys().chain(icons.keys()).cloned().collect();
    for k in keys {
        let hostname = candidates.get(&k)
            .filter(|s| s.len() == 1 && claimed.get(&(k.0.clone(), s.iter().next().unwrap().clone()))
                .is_some_and(|m| m.len() == 1))
            .map(|s| s.iter().next().unwrap().clone());
        let icon = icons.get(&k).filter(|s| s.len() == 1).map(|s| *s.iter().next().unwrap());
        if hostname.is_none() && icon.is_none() { continue }
        out.insert(k, Hint { hostname, icon });
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    const ZONE: &str = "br-lan";
    const MAC: &str = "02:00:00:00:00:01";
    const IP: &str = "192.0.2.10";
    const MAC2: &str = "02:00:00:00:00:02";
    const IP2: &str = "192.0.2.11";
    const V6: &str = "2001:db8::10";
    const ALIEN: &str = "198.51.100.245";

    fn bind(mac: &'static str, ip: &'static str, zone: &'static str, fresh: bool) -> Binding<'static> {
        Binding { zone, mac, ip, fresh, ambiguous: false }
    }
    fn a(name: &'static str, ip: &'static str, ttl: u32, seen: u64) -> Record<'static> {
        Record { zone: ZONE, name, data: Data::Addr(ip), ttl, seen, responder: ip }
    }
    fn ptr(instance: &'static str, service: &'static str, ttl: u32, seen: u64) -> Record<'static> {
        Record { zone: ZONE, name: service, data: Data::Name(instance), ttl, seen, responder: IP }
    }
    fn srv(instance: &'static str, target: &'static str, ttl: u32, seen: u64) -> Record<'static> {
        Record { zone: ZONE, name: instance, data: Data::Srv { port: 631, target }, ttl, seen, responder: IP }
    }
    fn key() -> (String, String) { (ZONE.to_owned(), MAC.to_owned()) }

    #[test]
    fn host_name_needs_one_fresh_unambiguous_binding() {
        let recs = [a("Printer.local", IP, 120, 100)];
        let h = derive(&recs, &[bind(MAC, IP, ZONE, true)], 150);
        assert_eq!(h.len(), 1);
        assert_eq!(h[&key()].hostname.as_deref(), Some("printer"));
        assert_eq!(h[&key()].icon, None);
        // A stale neighbour row is not evidence, an ambiguous row is not a device.
        assert!(derive(&recs, &[bind(MAC, IP, ZONE, false)], 150).is_empty());
        let mut bad = bind(MAC, IP, ZONE, true);
        bad.ambiguous = true;
        assert!(derive(&recs, &[bad], 150).is_empty());
        // No record for the bound address: no name, and no empty hint at all.
        assert!(derive(&[a("printer.local", "192.0.2.77", 120, 100)], &[bind(MAC, IP, ZONE, true)], 150).is_empty());
    }

    #[test]
    fn one_device_keeps_one_name_across_its_addresses() {
        let recs = [a("nas.local", IP, 120, 100), a("nas.local", "2001:db8::10", 120, 100)];
        let binds = [bind(MAC, IP, ZONE, true), bind(MAC, "2001:db8::10", ZONE, true)];
        let h = derive(&recs, &binds, 150);
        assert_eq!(h[&key()].hostname.as_deref(), Some("nas"));
        // Two different names for one device: neither is chosen.
        let recs = [a("a.local", IP, 120, 100), a("b.local", "2001:db8::10", 120, 100)];
        assert!(derive(&recs, &binds, 150).is_empty());
    }

    #[test]
    fn ambiguous_names_and_addresses_are_refused() {
        let binds = [bind(MAC, IP, ZONE, true)];
        // Two names for one address.
        let recs = [a("one.local", IP, 120, 100), a("two.local", IP, 120, 100)];
        assert!(derive(&recs, &binds, 150).is_empty());
        // One name for two devices.
        let recs = [a("tv.local", IP, 120, 100), a("tv.local", "192.0.2.11", 120, 100)];
        let binds = [bind(MAC, IP, ZONE, true), bind("02:00:00:00:00:02", "192.0.2.11", ZONE, true)];
        assert!(derive(&recs, &binds, 150).is_empty());
    }

    #[test]
    fn segment_conflicts_are_refused() {
        let recs = [a("printer.local", IP, 120, 100)];
        // One address bound to two MACs in this segment.
        let binds = [bind(MAC, IP, ZONE, true), bind("02:00:00:00:00:02", IP, ZONE, true)];
        assert!(derive(&recs, &binds, 150).is_empty());
        // The same MAC mentioned on another validated segment.
        let binds = [bind(MAC, IP, ZONE, true), bind(MAC, "192.0.2.99", "br-guest", false)];
        assert!(derive(&recs, &binds, 150).is_empty());
        // Records from another segment never reach this one.
        let other = [Record { zone: "br-guest", ..a("printer.local", IP, 120, 100) }];
        assert!(derive(&other, &[bind(MAC, IP, ZONE, true)], 150).is_empty());
        // No segment, no binding.
        assert!(derive(&recs, &[bind(MAC, IP, "", true)], 150).is_empty());
    }

    #[test]
    fn proxy_and_unknown_responder_are_refused() {
        let binds = [bind(MAC, IP, ZONE, true)];
        // A sleep proxy answers for an address that is not its own.
        let p = Record { responder: "192.0.2.99", ..a("printer.local", IP, 120, 100) };
        assert!(derive(&[p], &binds, 150).is_empty());
        for r in ["", "  ", "not-an-ip", "0.0.0.0", "224.0.0.251"] {
            let rec = Record { responder: r, ..a("printer.local", IP, 120, 100) };
            assert!(derive(&[rec], &binds, 150).is_empty(), "accepted responder {r:?}");
        }
        // The same answer on IPv6 needs the responder to be that IPv6 address.
        let v6 = [a("nas.local", "2001:db8::10", 120, 100)];
        let binds = [bind(MAC, "2001:db8::10", ZONE, true)];
        assert_eq!(derive(&v6, &binds, 150)[&key()].hostname.as_deref(), Some("nas"));
        let wrong = [Record { responder: IP, ..a("nas.local", "2001:db8::10", 120, 100) }];
        assert!(derive(&wrong, &binds, 150).is_empty());
    }

    #[test]
    fn only_plain_local_host_names_are_names() {
        let binds = [bind(MAC, IP, ZONE, true)];
        for name in ["Printer.local.", "PRINTER.LOCAL", "printer.LOCAL."] {
            assert_eq!(derive(&[a(name, IP, 120, 100)], &binds, 150)[&key()].hostname.as_deref(),
                Some("printer"), "{name}");
        }
        for name in ["_ipp._tcp.local", "_printer.local", "Printer._ipp._tcp.local", "sub.printer.local",
            "printer.local.arpa", "printer.lan", "printer", "local", "printer.local..", "-printer.local",
            "printer-.local", "prin\u{7}ter.local", "printer home.local", "printer..local", ""] {
            assert!(derive(&[a(name, IP, 120, 100)], &binds, 150).is_empty(), "accepted {name:?}");
        }
    }

    #[test]
    fn addresses_must_be_usable() {
        let binds = [bind(MAC, IP, ZONE, true)];
        for ip in ["0.0.0.0", "224.0.0.251", "127.0.0.1", "255.255.255.255", "::", "ff02::fb", "::1",
            "not-an-ip", "192.0.2.300", ""] {
            assert!(derive(&[a("printer.local", ip, 120, 100)], &binds, 150).is_empty(), "accepted {ip:?}");
        }
        // A garbled row elsewhere cannot poison a good binding.
        let binds = [bind("02:00:00:00:00:02", "0.0.0.0", ZONE, true), bind(MAC, IP, ZONE, true)];
        assert_eq!(derive(&[a("printer.local", IP, 120, 100)], &binds, 150).len(), 1);
    }

    #[test]
    fn unusable_macs_are_not_devices() {
        let recs = [a("printer.local", IP, 120, 100)];
        for mac in ["00:00:00:00:00:00", "03:00:00:00:00:01", "ff:ff:ff:ff:ff:ff", "02:00:00:00:00",
            "zz:00:00:00:00:01", "02-00-00-00-00-01", ""] {
            assert!(derive(&recs, &[bind(mac, IP, ZONE, true)], 150).is_empty(), "accepted {mac:?}");
        }
        // Case is not identity: the same MAC in upper case is the same device.
        let h = derive(&recs, &[bind("02:00:00:00:00:0A", IP, ZONE, true)], 150);
        assert_eq!(h[&(ZONE.to_owned(), "02:00:00:00:00:0a".to_owned())].hostname.as_deref(), Some("printer"));
    }

    #[test]
    fn ttl_zero_is_a_goodbye_and_ttl_expires() {
        let binds = [bind(MAC, IP, ZONE, true)];
        let announce = a("printer.local", IP, 120, 100);
        assert_eq!(derive(&[announce], &binds, 219)[&key()].hostname.as_deref(), Some("printer"));
        assert!(derive(&[announce], &binds, 220).is_empty(), "ttl is not honoured");
        let goodbye = Record { ttl: 0, seen: 150, ..announce };
        assert!(derive(&[announce, goodbye], &binds, 160).is_empty(), "goodbye ignored");
        assert_eq!(derive(&[announce], &binds, 100)[&key()].hostname.as_deref(), Some("printer"));
        // A fresh announcement after the goodbye is new evidence.
        let fresh = a("printer.local", IP, 120, 200);
        assert_eq!(derive(&[announce, goodbye, fresh], &binds, 250)[&key()].hostname.as_deref(), Some("printer"));
        // A goodbye older than the announcement does not cancel it.
        let early = Record { ttl: 0, seen: 90, ..announce };
        assert_eq!(derive(&[early, announce], &binds, 150)[&key()].hostname.as_deref(), Some("printer"));
        // Records stamped in the future are not evidence yet.
        assert!(derive(&[a("printer.local", IP, 120, 300)], &binds, 150).is_empty());
    }

    #[test]
    fn service_is_only_an_icon_hint() {
        let binds = [bind(MAC, IP, ZONE, true)];
        let recs = [a("printer.local", IP, 120, 100),
            ptr("Printer._ipp._tcp.local", "_ipp._tcp.local", 120, 100),
            srv("Printer._ipp._tcp.local", "printer.local", 120, 100)];
        let h = derive(&recs, &binds, 150);
        assert_eq!(h[&key()].icon, Some("printer"));
        assert_eq!(h[&key()].hostname.as_deref(), Some("printer"));
        // A service instance name is never the device name, and an unknown
        // service class is not an icon.
        let recs = [a("tv.local", IP, 120, 100),
            ptr("Living Room TV._airplay._tcp.local", "_airplay._tcp.local", 120, 100),
            srv("Living Room TV._airplay._tcp.local", "tv.local", 120, 100)];
        let h = derive(&recs, &binds, 150);
        assert_eq!(h[&key()].hostname.as_deref(), Some("tv"));
        assert_eq!(h[&key()].icon, None);
        // A service record without an address proof adds nothing to the device.
        let recs = [ptr("Printer._ipp._tcp.local", "_ipp._tcp.local", 120, 100),
            srv("Printer._ipp._tcp.local", "printer.local", 120, 100)];
        assert!(derive(&recs, &binds, 150).is_empty());
    }

    #[test]
    fn icon_needs_both_pointer_and_service_record() {
        let binds = [bind(MAC, IP, ZONE, true)];
        let host = a("printer.local", IP, 120, 100);
        let p = ptr("Printer._ipp._tcp.local", "_ipp._tcp.local", 120, 100);
        let s = srv("Printer._ipp._tcp.local", "printer.local", 120, 100);
        let alien = Record { responder:"198.51.100.245", ..p };
        assert_eq!(derive(&[host,alien,s],&binds,150)[&key()].icon,None);
        let only_srv = derive(&[host, s], &binds, 150);
        assert_eq!(only_srv[&key()].hostname.as_deref(), Some("printer"));
        assert_eq!(only_srv[&key()].icon, None);
        assert_eq!(derive(&[host, p], &binds, 150)[&key()].icon, None);
        // A pointer to another service type is not a confirmation.
        let wrong = ptr("Printer._ipp._tcp.local", "_hap._tcp.local", 120, 100);
        assert_eq!(derive(&[host, wrong, s], &binds, 150)[&key()].icon, None);
        // An expired pointer drops the icon while the name stays.
        let short = ptr("Printer._ipp._tcp.local", "_ipp._tcp.local", 60, 100);
        let h = derive(&[host, short, s], &binds, 170);
        assert_eq!(h[&key()].hostname.as_deref(), Some("printer"));
        assert_eq!(h[&key()].icon, None);
        // A goodbye withdraws the service at once.
        let bye = Record { ttl: 0, seen: 140, ..s };
        assert_eq!(derive(&[host, p, s, bye], &binds, 150)[&key()].icon, None);
    }

    #[test]
    fn conflicting_or_unknown_service_classes_stay_unlabelled() {
        let binds = [bind(MAC, IP, ZONE, true)];
        let host = a("printer.local", IP, 120, 100);
        let p_ipp = ptr("Printer._ipp._tcp.local", "_ipp._tcp.local", 120, 100);
        let s_ipp = srv("Printer._ipp._tcp.local", "printer.local", 120, 100);
        let p_hap = ptr("Bridge._hap._tcp.local", "_hap._tcp.local", 120, 100);
        let s_hap = srv("Bridge._hap._tcp.local", "printer.local", 120, 100);
        // Two different classes for one device: no pick.
        assert_eq!(derive(&[host, p_ipp, s_ipp, p_hap, s_hap], &binds, 150)[&key()].icon, None);
        // The same class from two instances is still one icon.
        let p2 = ptr("Printer2._ipp._tcp.local", "_ipp._tcp.local", 120, 100);
        let s2 = srv("Printer2._ipp._tcp.local", "printer.local", 120, 100);
        assert_eq!(derive(&[host, p_ipp, s_ipp, p2, s2], &binds, 150)[&key()].icon, Some("printer"));
        // Unknown and protocol-only service types are not device classes.
        for (service, instance) in [("_spotify-connect._tcp.local", "X._spotify-connect._tcp.local"),
            ("_airplay._tcp.local", "X._airplay._tcp.local"), ("_ssh._tcp.local", "X._ssh._tcp.local"),
            ("_services._dns-sd._udp.local", "_ipp._tcp.local")] {
            let recs = [host, ptr(instance, service, 120, 100), srv(instance, "printer.local", 120, 100)];
            assert_eq!(derive(&recs, &binds, 150)[&key()].icon, None, "labelled {service}");
        }
    }

    #[test]
    fn icon_target_must_be_one_bound_device() {
        let one = a("tv.local", IP, 120, 100);
        let two = a("tv.local", "192.0.2.11", 120, 100);
        let p = ptr("TV._ipp._tcp.local", "_ipp._tcp.local", 120, 100);
        let s = srv("TV._ipp._tcp.local", "tv.local", 120, 100);
        // The service target resolves to two different devices.
        let both = [bind(MAC, IP, ZONE, true), bind("02:00:00:00:00:02", "192.0.2.11", ZONE, true)];
        assert!(derive(&[one, two, p, s], &both, 150).is_empty());
        // One of the target addresses is unbound: no icon for the bound one.
        let h = derive(&[one, two, p, s], &[bind(MAC, IP, ZONE, true)], 150);
        assert_eq!(h[&key()].hostname.as_deref(), Some("tv"));
        assert_eq!(h[&key()].icon, None);
        // A service target that is itself a service name is not a host.
        let bad = srv("TV._ipt._tcp.local", "TV._ipp._tcp.local", 120, 100);
        let p_bad = ptr("TV._ipt._tcp.local", "_ipt._tcp.local", 120, 100);
        assert_eq!(derive(&[one, p_bad, bad], &[bind(MAC, IP, ZONE, true)], 150)[&key()].icon, None);
    }

    #[test]
    fn service_from_a_proxy_is_not_attributed() {
        let binds = [bind(MAC, IP, ZONE, true)];
        let host = a("printer.local", IP, 120, 100);
        let p = ptr("Printer._ipp._tcp.local", "_ipp._tcp.local", 120, 100);
        let s = Record { responder: "192.0.2.99",
            ..srv("Printer._ipp._tcp.local", "printer.local", 120, 100) };
        let h = derive(&[host, p, s], &binds, 150);
        assert_eq!(h[&key()].hostname.as_deref(), Some("printer"));
        assert_eq!(h[&key()].icon, None);
    }

    #[test]
    fn foreign_pointer_cannot_confirm_or_withdraw_a_service() {
        let binds = [bind(MAC, IP, ZONE, true)];
        let host = a("printer.local", IP, 120, 100);
        let p = ptr("Printer._ipp._tcp.local", "_ipp._tcp.local", 120, 100);
        let s = srv("Printer._ipp._tcp.local", "printer.local", 120, 100);
        // A pointer from an address nobody bound is not a confirmation.
        let alien_p = Record { responder: ALIEN, ..p };
        let alien_s = Record { responder: ALIEN, ..s };
        let h = derive(&[host, alien_p, s], &binds, 150);
        assert_eq!(h[&key()].hostname.as_deref(), Some("printer"));
        assert_eq!(h[&key()].icon, None);
        // Nor is a whole service announced by that address.
        assert_eq!(derive(&[host, alien_p, alien_s], &binds, 150)[&key()].icon, None);
        // A goodbye from that address cannot withdraw the owner's confirmation.
        let alien_bye = Record { ttl: 0, seen: 140, ..alien_p };
        let h = derive(&[host, p, s, alien_bye], &binds, 150);
        assert_eq!(h[&key()].icon, Some("printer"));
        // An alien announcement alongside the real one changes nothing.
        assert_eq!(derive(&[host, alien_p, p, s], &binds, 150)[&key()].icon, Some("printer"));
        // Unusable responders are refused exactly like unbound ones.
        for r in ["", "not-an-ip", "0.0.0.0", "224.0.0.251", "255.255.255.255", "::1"] {
            let rec = Record { responder: r, ..p };
            assert_eq!(derive(&[host, rec, s], &binds, 150)[&key()].icon, None,
                "accepted pointer responder {r:?}");
        }
    }

    #[test]
    fn pointer_from_another_bound_device_does_not_confirm_or_steal() {
        let binds = [bind(MAC, IP, ZONE, true), bind(MAC2, IP2, ZONE, true)];
        let key2 = (ZONE.to_owned(), MAC2.to_owned());
        let host = a("printer.local", IP, 120, 100);
        let p = ptr("Printer._ipp._tcp.local", "_ipp._tcp.local", 120, 100);
        let s = srv("Printer._ipp._tcp.local", "printer.local", 120, 100);
        let stranger = Record { responder: IP2, ..p };
        // A neighbour repeats the pointer, the printer never does: no icon at all.
        let h = derive(&[host, stranger, s], &binds, 150);
        assert_eq!(h[&key()].hostname.as_deref(), Some("printer"));
        assert_eq!(h[&key()].icon, None);
        assert!(!h.contains_key(&key2), "icon handed to the neighbour");
        // The neighbour's goodbye cannot withdraw the printer's own confirmation.
        let bye = Record { ttl: 0, seen: 140, ..stranger };
        let h = derive(&[host, p, s, bye], &binds, 150);
        assert_eq!(h[&key()].icon, Some("printer"));
        assert!(!h.contains_key(&key2), "icon handed to the neighbour");
        // A neighbour also claiming the host name resolves it to two devices,
        // so neither the name nor the icon survives.
        let liar = a("printer.local", IP2, 120, 100);
        assert!(derive(&[host, liar, p, s], &binds, 150).is_empty());
    }

    #[test]
    fn pointer_must_answer_for_the_target_host_address() {
        let binds = [bind(MAC, IP, ZONE, true), bind(MAC, V6, ZONE, true)];
        let host4 = a("printer.local", IP, 120, 100);
        let host6 = a("printer.local", V6, 120, 100);
        let p4 = ptr("Printer._ipp._tcp.local", "_ipp._tcp.local", 120, 100);
        let p6 = Record { responder: V6, ..p4 };
        let s4 = srv("Printer._ipp._tcp.local", "printer.local", 120, 100);
        let s6 = Record { responder: V6, ..s4 };
        // One device, two named addresses, both records from one of them.
        assert_eq!(derive(&[host4, host6, p4, s4], &binds, 150)[&key()].icon, Some("printer"));
        assert_eq!(derive(&[host4, host6, p6, s6], &binds, 150)[&key()].icon, Some("printer"));
        // Pointer and service record answered by different addresses of that
        // same device are not one confirmation.
        let h = derive(&[host4, host6, p6, s4], &binds, 150);
        assert_eq!(h[&key()].hostname.as_deref(), Some("printer"));
        assert_eq!(h[&key()].icon, None);
        assert_eq!(derive(&[host4, host6, p4, s6], &binds, 150)[&key()].icon, None);
        // An address of the same device that never named the host proves nothing.
        let binds = [bind(MAC, IP, ZONE, true), bind(MAC, IP2, ZONE, true)];
        let p2 = Record { responder: IP2, ..p4 };
        assert_eq!(derive(&[host4, p2, s4], &binds, 150)[&key()].icon, None);
        assert_eq!(derive(&[host4, p4, p2, s4], &binds, 150)[&key()].icon, Some("printer"));
    }

    #[test]
    fn icon_needs_a_fresh_binding_for_the_answering_address() {
        let host = a("printer.local", IP, 120, 100);
        let p = ptr("Printer._ipp._tcp.local", "_ipp._tcp.local", 120, 100);
        let s = srv("Printer._ipp._tcp.local", "printer.local", 120, 100);
        // A stale neighbour row is no evidence for the name or for the icon.
        assert!(derive(&[host, p, s], &[bind(MAC, IP, ZONE, false)], 150).is_empty());
        // An ambiguous row is not a device either.
        let mut amb = bind(MAC, IP, ZONE, true);
        amb.ambiguous = true;
        assert!(derive(&[host, p, s], &[amb], 150).is_empty());
        // A second row for the same device on another segment is contested.
        let binds = [bind(MAC, IP, ZONE, true), bind(MAC, IP2, "br-guest", true)];
        let h = derive(&[host, p, s], &binds, 150);
        assert_eq!(h.len(), 0);
        // A fresh row for the same device plus a stale second row keeps the icon.
        let binds = [bind(MAC, IP, ZONE, true), bind(MAC, IP2, ZONE, false)];
        assert_eq!(derive(&[host, p, s], &binds, 150)[&key()].icon, Some("printer"));
    }

    #[test]
    fn owner_goodbye_withdraws_its_own_service() {
        let binds = [bind(MAC, IP, ZONE, true)];
        let host = a("printer.local", IP, 120, 100);
        let p = ptr("Printer._ipp._tcp.local", "_ipp._tcp.local", 120, 100);
        let s = srv("Printer._ipp._tcp.local", "printer.local", 120, 100);
        let bye = Record { ttl: 0, seen: 140, ..p };
        let h = derive(&[host, p, s, bye], &binds, 150);
        assert_eq!(h[&key()].hostname.as_deref(), Some("printer"));
        assert_eq!(h[&key()].icon, None);
        // A new announcement after its own goodbye is fresh evidence again.
        let again = ptr("Printer._ipp._tcp.local", "_ipp._tcp.local", 120, 160);
        assert_eq!(derive(&[host, p, s, bye, again], &binds, 200)[&key()].icon, Some("printer"));
        // An expired pointer is not a confirmation either.
        let short = ptr("Printer._ipp._tcp.local", "_ipp._tcp.local", 60, 100);
        assert_eq!(derive(&[host, short, s], &binds, 170)[&key()].icon, None);
        // An expired service record drops the icon as well.
        let short_srv = srv("Printer._ipp._tcp.local", "printer.local", 60, 100);
        assert_eq!(derive(&[host, p, short_srv], &binds, 170)[&key()].icon, None);
    }

    #[test]
    fn service_evidence_does_not_cross_segments() {
        let binds = [bind(MAC, IP, ZONE, true)];
        let host = a("printer.local", IP, 120, 100);
        let p = Record { zone: "br-guest",
            ..ptr("Printer._ipp._tcp.local", "_ipp._tcp.local", 120, 100) };
        let s = Record { zone: "br-guest",
            ..srv("Printer._ipp._tcp.local", "printer.local", 120, 100) };
        let h = derive(&[host, p, s], &binds, 150);
        assert_eq!(h[&key()].hostname.as_deref(), Some("printer"));
        assert_eq!(h[&key()].icon, None);
        // A service confirmed on another segment never reaches this one.
        let binds = [bind(MAC, IP, ZONE, true), bind(MAC2, IP2, "br-guest", true)];
        let keys = derive(&[host, p, s], &binds, 150);
        assert!(keys.keys().all(|k| k == &key()), "service crossed segments");
    }
}
