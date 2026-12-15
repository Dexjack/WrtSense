// SPDX-License-Identifier: MIT
use super::*;
use std::{env,fs,io,path::Path};

// Only the trusted local adapter supplies the directory and scoped inputs.
fn string(s:&str)->String {
    let mut out=String::from("\"");
    for c in s.chars(){ match c {
        '"'=>out.push_str("\\\""),'\\'=>out.push_str("\\\\"),
        c if c.is_control()=>out.push_str(&format!("\\u{:04x}",c as u32)),
        _=>out.push(c),
    }}
    out.push('"');out
}
fn invalid()->io::Error {io::Error::new(io::ErrorKind::InvalidInput,"expected snapshot DIR ZONE TIME or set DIR ZONE MAC NAME ICON")}
fn nullable(n:Option<impl ToString>)->String {n.map_or_else(||"null".into(),|v|v.to_string())}

pub(super) fn main()->io::Result<()>{
    let args:Vec<_>=env::args().skip(1).collect();
    if args==["listen-mdns"] {return listener::listen();}
    match args.first().map(String::as_str){Some("snapshot"|"set")=>(),_=>return replay::main()}
    let [cmd,folder,zone,rest @ ..]=args.as_slice() else{return Err(invalid())};
    if zone.is_empty() || zone.len()>15 || !zone.bytes().all(|b|b.is_ascii_alphanumeric()||matches!(b,b'_'|b'.'|b'-')) {return Err(invalid());}
    let root=Path::new(folder);
    let path=root.join("labels.tsv");
    if cmd=="set" {
        let [mac,name,icon]=rest else{return Err(invalid())};
        return store::update(&path,zone,mac,name,icon);
    }
    let [time]=rest else{return Err(invalid())};
    let now=time.parse().map_err(|_|invalid())?;
    let labels=store::load(&path)?;
    let leases=fs::read_to_string(root.join("leases"))?;
    let neighbors=fs::read_to_string(root.join("neighbors"))?;
    let stations=fs::read_to_string(root.join("stations"))?;
    let reservations=fs::read_to_string(root.join("reservations"))?;
    let mut rows=snapshot::collect_scoped(&leases,&neighbors,&[zone],now,Some(zone));
    let radios=observations::augment(&mut rows,zone,&stations,&reservations);
    let ram=listener::ram().zip(namecache::boot_secs_now());
    let mut cache=namecache::Cache::default();
    let mut hints=BTreeMap::new();
    if let Some((dir,t))=&ram {
        namecache::load(&mut cache,&dir.join("names.tsv"),*t);
        cache.prune(*t);
        hints=listener::hints(dir,&neighbors,zone,t.as_secs());
    }
    // Missing collector output clears continuity. Only stations that actually
    // survived the scoped inventory merge can contribute a baseline or a rate.
    let traffic_pass=ram.as_ref().map(|(dir,t)|{
        let mut staged=traffic::staging(root).unwrap_or_default();
        let allowed:std::collections::BTreeSet<_>=rows.iter().filter(|r|r.assoc && !r.ip_conflict)
            .filter_map(Registry::key).map(|(_,mac)|mac).collect();
        staged.retain(|mac,_|allowed.contains(mac));
        let previous=traffic::load(&dir.join(traffic::FILE));
        traffic::pass(zone,&staged,&previous,t.as_secs())
    });
    let speeds=traffic_pass.as_ref().map(|p|&p.readings);
    let mut reg=Registry::default();
    let mut output=Vec::new();
    for row in rows {
        let Some(key)=Registry::key(&row) else {cache.forget(zone,row.mac);continue};
        let (mut alias,mut forced)=("","");
        if let Some((name,icon))=labels.get(&key){
            alias=name;forced=icon;
            if !alias.is_empty(){reg.edit(&row,0,Some(alias));}
        }
        let mut card=reg.card(&row,false);
        let hint=hints.get(&key);
        if let Some((_,t))=&ram {
            // Manual labels and mDNS never extend the DHCP cache lifetime.
            // A disputed address makes the cached name unusable: forget it.
            if row.ip_conflict {
                cache.learn(&namecache::Evidence{zone,mac:row.mac,name:"",ambiguous:true},*t);
            } else if card.sources[0]=="DHCP" && card.present {
                cache.learn(&namecache::Evidence{zone,mac:row.mac,name:&card.fields[0],ambiguous:false},*t);
            }
            if alias.is_empty() && !row.ip_conflict && card.sources[0]!="UCI" && !namecache::is_name(&card.fields[0]) {
                if let Some(host)=hint.and_then(|h|h.hostname.as_deref()).filter(|s|namecache::is_name(s)) {
                    card.fields[0]=host.to_owned();card.sources[0]="mDNS".into();
                } else if let Some(old)=cache.get(zone,row.mac,*t){
                    card.fields[0]=old.to_owned();card.sources[0]="cache".into();
                }
            }
        }
        let auto=icons::choice(&card).0;
        let icon=if !forced.is_empty(){forced}
            else if auto!="unknown"{auto}
            else if row.ip_conflict{"unknown"}
            else {hint.and_then(|h|h.icon).unwrap_or(auto)};
        // Radio readings are keyed by MAC, but a disputed row is not a confirmed
        // device on this segment: its metrics are withheld with its address.
        let (signal,freq)=if row.ip_conflict {(None,None)} else {radios.get(&key).copied().unwrap_or_default()};
        let speed=if row.ip_conflict {None} else {speeds.and_then(|s|s.get(&key))};
        output.push(format!(concat!("{{\"zone\":{},\"mac\":{},\"ip\":{},\"name\":{},\"icon\":{},",
            "\"wifi\":{},\"present\":{},\"source\":{},\"alias\":{},\"override\":{},",
            "\"signal_dbm\":{},\"frequency_mhz\":{},",
            "\"download_bps\":{},\"upload_bps\":{},\"traffic_interval_seconds\":{}}}"),
            string(zone),string(&key.1),string(row.ip),string(&card.fields[0]),string(icon),row.assoc,card.present,
            string(&card.sources[0]),string(alias),string(forced),nullable(signal),nullable(freq),
            nullable(speed.map(|r|r.download)),nullable(speed.map(|r|r.upload)),
            nullable(speed.map(|r|r.interval))));
    }
    if let Some((dir,t))=ram {
        if env::var_os("WRTSENSE_READONLY").is_none(){
            let _=namecache::save(&cache,&dir.join("names.tsv"),t);
            // The next call compares against this sample; a read-only call never
            // moves the baseline, so it cannot swallow an interval.
            if let Some(p)=&traffic_pass {let _=traffic::save(&p.next,&dir.join(traffic::FILE));}
        }
    }
    println!("{{\"devices\":[{}]}}",output.join(","));Ok(())
}
