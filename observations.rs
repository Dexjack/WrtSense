use super::*;
use std::collections::{BTreeMap,BTreeSet};
// One call covers exactly one verified LAN segment: `zone`. `stations` is
// hostapd output ("MAC\tassoc\tauthorized[\tsignal_dbm\tfrequency_mhz]"), `reservations` is the UCI host
// list ("MAC\tname"). Stations may add a row, because a device without an
// address is still a device; reservations only label rows that already exist.
// Everything merges through Registry::key, so a label can never land on another
// segment, on an ambiguous binding or on a duplicate row.
fn addr_key(zone:&str,mac:&str)->Option<Key> {
    Registry::key(&Row{zone,mac,..Row::default()})
}
// The address is already known to rows but cannot be keyed: ambiguous binding,
// multicast/zero/garbled address, or the same MAC seen on another segment.
fn blocked(rows:&[Row],zone:&str,mac:&str)->bool {
    rows.iter().any(|r| r.mac.eq_ignore_ascii_case(mac) &&
        (r.zone!=zone || Registry::key(r).is_none()))
}
// Names come from a config file, so they obey the same limits as owner edits.
fn name_ok(name:&str)->bool {
    !name.is_empty() && name.len()<=128 && !name.chars().any(char::is_control)
}
type Radio = (Option<i16>, Option<u16>);
pub(super) fn augment<'a>(rows:&mut Vec<Row<'a>>,zone:&'a str,stations:&'a str,reservations:&'a str) -> BTreeMap<Key,Radio> {
    let mut radios=BTreeMap::new();
    if zone.trim().is_empty() {return radios}
    // Two rows for one key are a conflict: neither gets a label.
    let mut owners=BTreeMap::<Key,Vec<usize>>::new();
    for (i,r) in rows.iter().enumerate() {
        if let Some(k)=Registry::key(r) {owners.entry(k).or_default().push(i);}
    }
    for line in stations.lines() {
        let fields:Vec<_>=line.split('\t').collect();
        let [mac,assoc,auth,metrics @ ..]=fields.as_slice() else {continue};
        let radio=match metrics {
            [] => (None,None),
            [signal,freq] => (signal.parse::<i16>().ok().filter(|v|(-127..=-1).contains(v)),
                freq.parse::<u16>().ok().filter(|v|matches!(v,2400..=2500|4900..=5924|5925..=7125))),
            _ => continue,
        };
        if assoc.trim()!="1" || auth.trim()!="1" {continue}
        let mac=mac.trim();
        let Some(k)=addr_key(zone,mac) else {continue};
        if blocked(rows,zone,mac) {continue}
        let alone=owners.get(&k).and_then(|v| if v.len()==1 {Some(v[0])} else {None});
        match alone {
            Some(i) => rows[i].assoc=true,
            None if owners.contains_key(&k) => continue, // duplicate rows: skip
            None => {
                let at=rows.len();
                rows.push(Row{zone,mac,assoc:true,..Row::default()});
                owners.insert(k.clone(),vec![at]);
            }
        }
        // A roam can leave the same MAC reported by two BSSes in one sample.
        radios.entry(k).and_modify(|v| *v=(None,None)).or_insert(radio);
    }
    let mut names=BTreeMap::<Key,BTreeSet<&str>>::new();
    for line in reservations.lines() {
        let fields:Vec<_>=line.split('\t').collect();
        let [mac,name]=fields.as_slice() else {continue};
        let name=name.trim();
        if !name_ok(name) {continue}
        let Some(k)=addr_key(zone,mac.trim()) else {continue};
        names.entry(k).or_default().insert(name);
    }
    for (k,seen) in names {
        if seen.len()!=1 {continue} // two names for one address: label nothing
        let Some(i)=owners.get(&k).and_then(|v| if v.len()==1 {Some(v[0])} else {None})
            else {continue}; // reservations never create rows
        let r=&mut rows[i];
        // "*", "-" and "?" are placeholders in the current UI, not a name.
        if !matches!(r.uci.trim(),""|"*"|"-"|"?") {continue}
        r.uci=seen.first().copied().unwrap();
    }
    radios
}
#[test] fn station_without_address(){
    let zone="br-lan"; let mut rows=Vec::new();
    augment(&mut rows,zone,"02:00:00:00:00:01\t1\t1\n","");
    assert_eq!(rows.len(),1);
    assert!(rows[0].assoc && !rows[0].ambiguous);
    assert_eq!((rows[0].zone,rows[0].mac,rows[0].ip,rows[0].uci),(zone,"02:00:00:00:00:01","",""));
}
#[test] fn station_flags_are_strict(){
    let zone="br-lan";
    for line in ["02:00:00:00:00:01\t0\t1","02:00:00:00:00:01\t1\t0","02:00:00:00:00:01\t1",
        "02:00:00:00:00:01\t1\t1\t1","02:00:00:00:00:01 1 1","02:00:00:00:00:01\tyes\t1",
        "03:00:00:00:00:01\t1\t1","00:00:00:00:00:00\t1\t1","02:00:00:00:00:01\t1\t1x",
        "02:00:00:00:00:0\t1\t1","02:00:00:00-00:01\t1\t1","zz:00:00:00:00:01\t1\t1"] {
        let mut rows=Vec::new();
        augment(&mut rows,zone,line,"");
        assert!(rows.is_empty(),"accepted {line:?}");
    }
}
#[test] fn merges_existing_row_and_labels_it(){
    let zone="br-lan";
    let mut rows=vec![Row{zone,mac:"02:00:00:00:00:0a",ip:"192.0.2.5",lease:"SM-X700",..Row::default()}];
    augment(&mut rows,zone,"02:00:00:00:00:0A\t1\t1","02:00:00:00:00:0A\tПланшет");
    assert_eq!(rows.len(),1);
    assert!(rows[0].assoc);
    assert_eq!((rows[0].ip,rows[0].lease,rows[0].uci),("192.0.2.5","SM-X700","Планшет"));
    // Idempotent: a second observation must not add or overwrite anything.
    augment(&mut rows,zone,"02:00:00:00:00:0a\t1\t1","02:00:00:00:00:0a\tПланшет");
    assert_eq!(rows.len(),1);
    assert_eq!(rows[0].uci,"Планшет");
}
#[test] fn other_zone_is_a_conflict(){
    let mut rows=vec![Row{zone:"br-guest",mac:"02:00:00:00:00:01",ip:"192.0.2.5",..Row::default()}];
    augment(&mut rows,"br-lan","02:00:00:00:00:01\t1\t1","02:00:00:00:00:01\tПринтер");
    assert_eq!(rows.len(),1);
    assert_eq!(rows[0].zone,"br-guest");
    assert!(!rows[0].assoc && rows[0].uci.is_empty());
}
#[test] fn ambiguous_and_duplicate_rows_are_skipped(){
    let zone="br-lan"; let iso="02:00:00:00:00:01";
    let one=|| Row{zone,mac:iso,ip:"192.0.2.5",..Row::default()};
    let mut rows=vec![Row{ambiguous:true,..one()}];
    augment(&mut rows,zone,"02:00:00:00:00:01\t1\t1","02:00:00:00:00:01\tПринтер");
    assert_eq!(rows.len(),1);
    assert!(!rows[0].assoc && rows[0].uci.is_empty());
    let mut rows=vec![one(),Row{ip:"192.0.2.6",..one()}];
    augment(&mut rows,zone,"02:00:00:00:00:01\t1\t1","02:00:00:00:00:01\tПринтер");
    assert_eq!(rows.len(),2);
    assert!(rows.iter().all(|r|!r.assoc && r.uci.is_empty()));
}
#[test] fn reservations_never_create_rows(){
    let mut rows=Vec::new();
    augment(&mut rows,"br-lan","","02:00:00:00:00:01\tПринтер");
    assert!(rows.is_empty());
}
#[cfg(test)]
fn owned(s:String)->&'static str {Box::leak(s.into_boxed_str())}
#[test] fn reservation_conflicts_and_limits(){
    let zone="br-lan"; let mac="02:00:00:00:00:01";
    let row=|uci| Row{zone,mac,ip:"192.0.2.5",uci,..Row::default()};
    let mut rows=vec![row("Старое")];
    augment(&mut rows,zone,"","02:00:00:00:00:01\tНовое");
    assert_eq!(rows[0].uci,"Старое");
    // Two names for one address: leave the row alone.
    let mut rows=vec![row("")];
    augment(&mut rows,zone,"","02:00:00:00:00:01\tПервое\n02:00:00:00:00:02\tВторое\n02:00:00:00:00:01\tВторое");
    assert!(rows.iter().all(|r|r.uci.is_empty()));
    // A placeholder is not a name, so a verified reservation may replace it.
    let mut rows=vec![row("*")];
    augment(&mut rows,zone,"","02:00:00:00:00:01\tПринтер");
    assert_eq!(rows[0].uci,"Принтер");
    for bad in ["","   ","\u{7}","\n","x\u{1b}y","слово"] {
        let mut rows=vec![row("")];
        let line=owned(format!("02:00:00:00:00:01\t{bad}"));
        if bad=="слово" {augment(&mut rows,zone,"",line); assert_eq!(rows[0].uci,"слово"); continue}
        augment(&mut rows,zone,"",line);
        assert_eq!(rows[0].uci,"", "accepted {bad:?}");
    }
    let mut rows=vec![row("")];
    augment(&mut rows,zone,"",owned(format!("02:00:00:00:00:01\t{}","x".repeat(129))));
    assert_eq!(rows[0].uci,"");
    let wide=owned(format!("02:00:00:00:00:01\t{}","x".repeat(128)));
    let mut rows=vec![row("")];
    augment(&mut rows,zone,"",wide);
    assert_eq!(rows[0].uci.len(),128);
    // Reservations for other addresses or rows with extra columns stay local.
    let mut rows=vec![row("")];
    augment(&mut rows,zone,"","02:00:00:00:00:01");
    augment(&mut rows,zone,"","02:00:00:00:00:01\tимя\tлишнее");
    assert_eq!(rows[0].uci,"");
}
#[test] fn empty_zone_is_a_noop(){
    let mut rows=Vec::new();
    for zone in ["","  ","\t"] {
        augment(&mut rows,zone,"02:00:00:00:00:01\t1\t1","02:00:00:00:00:01\tПринтер");
    }
    assert!(rows.is_empty());
    let mut rows=vec![Row{zone:"br-lan",mac:"02:00:00:00:00:01",ip:"192.0.2.5",..Row::default()}];
    augment(&mut rows,"","02:00:00:00:00:01\t1\t1","02:00:00:00:00:01\tПринтер");
    assert!(!rows[0].assoc && rows[0].uci.is_empty());
}
#[test] fn snapshot_rows_get_observations(){
    let leases="200 02:00:00:00:00:01 192.0.2.1 GPJ41 *";
    let seen="192.0.2.1 dev br-lan lladdr 02:00:00:00:00:01 REACHABLE";
    let mut rows=snapshot::collect(leases,seen,&["br-lan","br-guest"],100);
    assert_eq!(rows.len(),1);
    augment(&mut rows,"br-lan",
        "02:00:00:00:00:01\t1\t1\n02:00:00:00:00:02\t1\t1\n02:00:00:00:00:03\t1\t0",
        "02:00:00:00:00:01\tТелефон\n02:00:00:00:00:99\tЧужое\n02:00:00:00:00:02\tПриставка");
    assert_eq!(rows.len(),2);
    let known=rows.iter().find(|r|r.mac=="02:00:00:00:00:01").unwrap();
    let fresh=rows.iter().find(|r|r.mac=="02:00:00:00:00:02").unwrap();
    assert!(known.assoc && known.fresh_neighbor);
    assert_eq!((known.ip,known.lease,known.uci),("192.0.2.1","GPJ41","Телефон"));
    assert!(fresh.assoc && fresh.fresh_neighbor==false && fresh.ip.is_empty());
    assert_eq!((fresh.zone,fresh.uci),("br-lan","Приставка"));
    let reg=Registry::default();
    // No lease, no address: an authorized station is still shown and named.
    assert!(reg.card(fresh,false).present);
    assert_eq!(reg.card(fresh,true).fields[0],"Приставка");
    assert!(rows.iter().all(|r|r.mac!="02:00:00:00:00:03" && r.mac!="02:00:00:00:00:99"));
}
