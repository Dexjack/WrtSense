use super::*;
use std::net::IpAddr;
// Offline snapshots. An allowed L3 interface must correspond to one segment.
pub(super) fn collect<'a>(leases:&'a str,neighbors:&'a str,zones:&[&str],now:u64)->Vec<Row<'a>> {
    collect_scoped(leases,neighbors,zones,now,None)
}
// scope is an explicit assertion about this lease file, not the UI zone filter.
pub(super) fn collect_scoped<'a>(leases:&'a str,neighbors:&'a str,zones:&[&str],now:u64,scope:Option<&'a str>)->Vec<Row<'a>> {
    let mut by_key=BTreeMap::<Key,Row>::new();
    let mut owners=BTreeMap::<&str,std::collections::BTreeSet<Key>>::new();
    // Every address each source claims for one MAC, per address family. Two
    // different addresses are a dispute: neither is preferred for being last read.
    let mut claims=BTreeMap::<Key,(std::collections::BTreeSet<&'a str>,std::collections::BTreeSet<&'a str>)>::new();
    for line in neighbors.lines(){
        let fields:Vec<_>=line.split_ascii_whitespace().collect();
        let [ip,"dev",zone,"lladdr",mac,rest @ ..]=fields.as_slice() else {continue};
        let Ok(addr)=ip.parse::<IpAddr>() else {continue};
        if !zones.contains(zone) || addr.is_unspecified() || addr.is_multicast() || addr.is_loopback(){continue;}
        let fresh=match rest.last(){Some(&"REACHABLE")=>true,Some(&("STALE"|"DELAY"|"PROBE"|"PERMANENT"))=>false,_=>continue};
        let row=Row{zone,mac,ip,fresh_neighbor:fresh,..Row::default()};
        let Some(k)=Registry::key(&row) else {continue};
        owners.entry(ip).or_default().insert(k.clone());
        let family=claims.entry(k.clone()).or_default();
        if addr.is_ipv4() {family.0.insert(ip);} else {family.1.insert(ip);}
        let r=by_key.entry(k).or_insert(row);
        if addr.is_ipv4() && (r.ip.contains(':') || fresh){r.ip=ip;}
        r.fresh_neighbor|=fresh;
    }
    let mut names=BTreeMap::<Key,std::collections::BTreeSet<&str>>::new();
    let mut pending=BTreeMap::<(&str,&str),Vec<Row>>::new();
    for line in leases.lines(){
        let fields:Vec<_>=line.split_ascii_whitespace().collect();
        let [expiry,mac,ip,name,_]=fields.as_slice() else {continue};
        let Ok(end)=expiry.parse::<u64>() else {continue};
        if end!=0 && end<=now {continue;}
        if let Some(zone)=scope {
            let Ok(addr)=ip.parse::<std::net::Ipv4Addr>() else {continue};
            if !zones.contains(&zone) || addr.is_unspecified() || addr.is_multicast() || addr.is_loopback() || addr.is_broadcast(){continue;}
            let candidate=Row{zone,mac,ip,lease:name,..Row::default()};
            if Registry::key(&candidate).is_some(){pending.entry((zone,ip)).or_default().push(candidate);}
            continue;
        }
        let Some(keys)=owners.get(ip) else {continue};
        if keys.len()!=1 {continue;}
        let k=keys.first().unwrap();
        if k.1.eq_ignore_ascii_case(mac) && by_key[k].ip==*ip {
            names.entry(k.clone()).or_default().insert(name);
        }
    }
    // A lease describes one MAC at one address: a shared address, a second lease
    // or an address that neighbour evidence gives to another MAC is never a claim.
    let mut leased=Vec::new();
    for ((zone,ip),group) in pending {
        if group.len()!=1 {continue;}
        let candidate=group.into_iter().next().unwrap();
        let k=Registry::key(&candidate).unwrap();
        if owners.get(ip).is_some_and(|keys|keys.iter().any(|other|other.0==zone && *other!=k)){continue;}
        claims.entry(k.clone()).or_default().0.insert(ip);
        leased.push((k,candidate));
    }
    for (k,candidate) in leased {
        let r=by_key.entry(k.clone()).or_insert_with(||candidate.clone());
        // An IPv6 neighbour entry yields to the IPv4 address of its own lease.
        if r.ip.contains(':'){r.ip=candidate.ip;}
        if r.ip==candidate.ip {names.entry(k).or_default().insert(candidate.lease);}
    }
    for (k,v) in names {if v.len()==1 {by_key.get_mut(&k).unwrap().lease=v.first().unwrap();}}
    // Where the address is disputed the row keeps its own evidence, its labels and
    // its place in the list, and loses the address and the lease that named it.
    for (k,r) in by_key.iter_mut() {
        if let Some((v4,v6))=claims.get(k) {
            if v4.len()>1 || (v4.is_empty() && v6.len()>1) {r.ip="";r.lease="";r.ip_conflict=true;}
        }
    }
    by_key.into_values().collect()
}
#[test] fn lease_bindings(){
    let leases="200 02:00:00:00:00:01 192.0.2.1 SM-X700 *";
    let seen="192.0.2.1 dev br-lan lladdr 02:00:00:00:00:01 REACHABLE";
    let zones=["br-lan","br-alt"];
    let list=collect(leases,seen,&zones,100);
    assert_eq!(list.len(),1); assert_eq!(list[0].lease,"SM-X700");
    assert!(list[0].fresh_neighbor);
    assert!(collect(leases,seen,&zones,201)[0].lease.is_empty());
    let other=seen.replace(":01 ",":02 ");
    assert!(collect(leases,&other,&zones,100)[0].lease.is_empty());
    let dup=format!("{seen}\n{}",seen.replace("br-lan","br-alt"));
    let two=collect(leases,&dup,&zones,100);
    assert_eq!(two.len(),2); assert!(two.iter().all(|r|r.lease.is_empty()));
    assert!(collect(leases,seen,&["br-alt"],100).is_empty());
    assert!(!collect(leases,&seen.replace("REACHABLE","STALE"),&zones,100)[0].fresh_neighbor);
}
#[test] fn one_mac_two_addresses_keeps_one_row_without_an_address(){
    let mac="02:00:00:00:00:09"; let zones=["br-lan"];
    let a=format!("192.0.2.9 dev br-lan lladdr {mac} REACHABLE");
    let b=format!("192.0.2.19 dev br-lan lladdr {mac} REACHABLE");
    let lines=[a.as_str(),b.as_str(),a.as_str()];
    // Every order of the same evidence must give one answer: the address is
    // disputed, the device is not, and no line is preferred for being last.
    let mut answers=std::collections::BTreeSet::new();
    for i in 0..3 { for j in 0..3 { if j==i {continue} for k in 0..3 { if k==i || k==j {continue}
        let text=format!("{}\n{}\n{}",lines[i],lines[j],lines[k]);
        let rows=collect_scoped("",&text,&zones,100,Some("br-lan"));
        assert_eq!(rows.len(),1,"{text}");
        assert_eq!(rows[0].ip,"","a disagreed address is withheld: {text}");
        assert!(rows[0].fresh_neighbor,"the device is still on this segment: {text}");
        assert!(!rows[0].ambiguous,"a disputed address is not a disputed device");
        assert!(Registry::key(&rows[0]).is_some(),"the row stays a valid device");
        answers.insert(rows[0].ip.to_owned());
    }}}
    assert_eq!(answers.len(),1,"every order must give the same answer");
}
#[test] fn lease_and_neighbour_disagreement_keeps_the_device(){
    let zone="br-lan";
    let lease="200 02:00:00:00:00:28 192.0.2.30 Anna-iPhone *";
    let seen="192.0.2.31 dev br-lan lladdr 02:00:00:00:00:28 REACHABLE";
    let rows=collect_scoped(lease,seen,&[zone],100,Some(zone));
    assert_eq!(rows.len(),1,"the device must not disappear");
    assert_eq!((rows[0].ip,rows[0].lease),("",""),"no address is trusted and no DHCP name moves");
    assert!(rows[0].fresh_neighbor && !rows[0].ambiguous);
    assert!(Registry::key(&rows[0]).is_some());
    // The same disagreement with a stale neighbour entry.
    let stale=seen.replace("REACHABLE","STALE");
    let rows=collect_scoped(lease,&stale,&[zone],100,Some(zone));
    assert_eq!(rows.len(),1);
    assert_eq!((rows[0].ip,rows[0].lease),("","")); assert!(!rows[0].fresh_neighbor);
    // Two leases for one MAC disagree in the same way: one device, no address, no name.
    let two="200 02:00:00:00:00:29 192.0.2.40 Tablet *\n200 02:00:00:00:00:29 192.0.2.41 Tablet *";
    let reversed=two.lines().rev().collect::<Vec<_>>().join("\n");
    for order in [two,reversed.as_str()] {
        let rows=collect_scoped(order,"",&[zone],100,Some(zone));
        assert_eq!(rows.len(),1);
        assert_eq!((rows[0].ip,rows[0].lease),("",""));
        assert!(!rows[0].ambiguous && !rows[0].fresh_neighbor);
    }
}
#[test] fn addresses_are_compared_within_their_family(){
    let zone="br-lan"; let lease="200 02:00:00:00:00:01 192.0.2.1 GPJ41 *";
    // One IPv4 and one IPv6 entry are a dual-stack device, not a disagreement.
    for seen in ["192.0.2.1 dev br-lan lladdr 02:00:00:00:00:01 REACHABLE\nfe80::1 dev br-lan lladdr 02:00:00:00:00:01 REACHABLE",
                 "fe80::1 dev br-lan lladdr 02:00:00:00:00:01 REACHABLE\n192.0.2.1 dev br-lan lladdr 02:00:00:00:00:01 REACHABLE"] {
        let rows=collect_scoped(lease,seen,&[zone],100,Some(zone));
        assert_eq!(rows.len(),1);
        assert_eq!((rows[0].ip,rows[0].lease),("192.0.2.1","GPJ41"),"{seen}");
    }
    // The lease still fills the address of an IPv6-only row, as before.
    let rows=collect_scoped(lease,"fe80::1 dev br-lan lladdr 02:00:00:00:00:01 REACHABLE",&[zone],100,Some(zone));
    assert_eq!((rows[0].ip,rows[0].lease),("192.0.2.1","GPJ41"));
    // Two IPv6 addresses are the same kind of disagreement as two IPv4 ones.
    let rows=collect_scoped("","fe80::1 dev br-lan lladdr 02:00:00:00:00:01 REACHABLE\nfe80::2 dev br-lan lladdr 02:00:00:00:00:01 REACHABLE",&[zone],100,Some(zone));
    assert_eq!(rows.len(),1); assert_eq!(rows[0].ip,"");
}
#[test] fn duplicate_address_never_merges_names_or_transfers_evidence(){
    let zone="br-lan"; let a="02:00:00:00:00:10";
    let seen="192.0.2.10 dev br-lan lladdr 02:00:00:00:00:10 REACHABLE\n192.0.2.10 dev br-lan lladdr 02:00:00:00:00:11 REACHABLE";
    // Direct neighbour evidence keeps one row per device, each with its own address.
    let rows=collect_scoped("",seen,&[zone],100,Some(zone));
    assert_eq!(rows.len(),2);
    assert!(rows.iter().all(|r|r.ip=="192.0.2.10" && !r.ambiguous));
    for leases in ["200 02:00:00:00:00:10 192.0.2.10 Alpha *\n200 02:00:00:00:00:11 192.0.2.10 Beta *",
                   "200 02:00:00:00:00:11 192.0.2.10 Beta *\n200 02:00:00:00:00:10 192.0.2.10 Alpha *"] {
        // Two leases for one address name nobody, whichever line comes last.
        let rows=collect_scoped(leases,seen,&[zone],100,Some(zone));
        assert_eq!(rows.len(),2);
        assert!(rows.iter().all(|r|r.lease.is_empty() && r.ip=="192.0.2.10"));
        // With no neighbour evidence at all such a lease invents no device.
        assert!(collect_scoped(leases,"",&[zone],100,Some(zone)).is_empty());
    }
    // A lease cannot take an address that the neighbour table gives to another MAC.
    let rows=collect_scoped("200 02:00:00:00:00:12 192.0.2.10 Hijack *",
        "192.0.2.10 dev br-lan lladdr 02:00:00:00:00:10 REACHABLE",&[zone],100,Some(zone));
    assert_eq!(rows.len(),1);
    assert_eq!((rows[0].mac,rows[0].lease,rows[0].ip),(a,"","192.0.2.10"));
    // A lease against a foreign owner is refused even if that MAC has its own row.
    let rows=collect_scoped("200 02:00:00:00:00:12 192.0.2.10 Hijack *",
        "192.0.2.10 dev br-lan lladdr 02:00:00:00:00:10 REACHABLE\n192.0.2.11 dev br-lan lladdr 02:00:00:00:00:12 REACHABLE",
        &[zone],100,Some(zone));
    assert_eq!(rows.len(),2);
    assert!(rows.iter().all(|r|r.lease.is_empty() && !r.ambiguous));
    assert_eq!(rows.iter().find(|r|r.mac=="02:00:00:00:00:12").unwrap().ip,"192.0.2.11");
}
#[test] fn cold_scoped_lease(){
    let lease="200 02:00:00:00:00:01 192.0.2.1 GPJ41 *";
    let rows=collect(lease,"",&["lan"],100);
    assert!(rows.is_empty(),"a filter is not evidence of lease origin");
    let rows=collect_scoped(lease,"",&["lan"],100,Some("lan"));
    assert_eq!(rows.len(),1);
    assert_eq!(rows[0].lease,"GPJ41");
    assert!(!Registry::default().card(&rows[0],false).present);
    assert!(collect_scoped(lease,"",&["lan"],200,Some("lan")).is_empty());
    assert!(collect_scoped(lease,"",&["lan"],100,Some("guest")).is_empty());
    let other="192.0.2.1 dev lan lladdr 02:00:00:00:00:02 REACHABLE";
    let current=collect_scoped(lease,other,&["lan"],100,Some("lan"));
    assert_eq!(current.len(),1);assert!(current[0].lease.is_empty());
}
