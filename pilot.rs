// Local pilot. Run: rustc --edition=2021 --test pilot.rs && ./pilot --nocapture
mod icons;
mod namecache;
mod mdns;
mod wire;
#[cfg(not(test))]
mod listener;
mod store;
mod observations;
mod traffic;
#[cfg(not(test))]
mod service;
mod rules;
mod snapshot;
mod vendor;
mod replay;
#[cfg(not(test))]
fn main() -> std::io::Result<()> {service::main()}
use std::collections::BTreeMap;
type Key = (String,String); // validated LAN segment and MAC, never IP
#[derive(Default, Debug, Clone)]
struct Row<'a> {
    zone:&'a str, mac:&'a str, ip:&'a str, uci:&'a str, lease:&'a str,
    assoc:bool, fresh_neighbor:bool, ambiguous:bool, ip_conflict:bool, vendor:&'a str, prl:&'a str,
}
#[derive(Default)]
struct Registry(BTreeMap<Key, [Option<String>;3]>);
#[derive(Debug,Default,PartialEq)]
struct Card { icon_seed:&'static str, hint:Option<&'static str>, fields:[String;3], sources:[String;3], present:bool }
impl Registry {
    fn key(r:&Row)->Option<Key>{
        let bytes:Vec<_>=r.mac.split(':').collect();
        if r.ambiguous || r.zone.trim().is_empty() || bytes.len()!=6 ||
            !bytes.iter().all(|b| b.len()==2 && b.bytes().all(|c|c.is_ascii_hexdigit())) ||
            r.mac=="00:00:00:00:00:00" || u8::from_str_radix(bytes[0],16).ok()? & 1 != 0 {return None;}
        Some((r.zone.into(),r.mac.to_ascii_lowercase()))
    }
    fn edit(&mut self, r:&Row,i:usize,v:Option<&str>)->bool {
        let Some(k)=Self::key(r) else{return false};
        if i>=3 || v.is_some_and(|x|x.trim().is_empty() || x.len()>128 || x.chars().any(char::is_control)){return false;}
        self.0.entry(k).or_default()[i]=v.map(|x|x.trim().to_owned()); true
    }
    fn card(&self,r:&Row,extended:bool)->Card {
        let mut c=Card::default();
        let Some(k)=Self::key(r) else{return c};
        // A disputed address proves nothing about presence, but a fresh neighbour
        // entry or an association still says the device is on this segment.
        c.present=r.assoc || (r.fresh_neighbor && (r.ip_conflict || r.ip.parse::<std::net::IpAddr>().is_ok()));
        // A reservation names the MAC of this zone; a DHCP lease names an address,
        // so a disputed address removes the lease name and keeps the reservation.
        for (v,src) in [(r.uci,"UCI"),(r.lease,"DHCP")] {
            if src=="DHCP" && r.ip_conflict {continue;}
            // A generic interface label is not a name; the owner's own label is.
            if namecache::is_name(v.trim()) && v.len()<=128 && !v.chars().any(char::is_control){
                c.fields[0]=v.trim().into(); c.sources[0]=src.into(); break;
            }
        }
        // Identity follows the same rule: no model, family or type from a lease
        // whose address is in dispute.
        if !r.ip_conflict {
            if let Some((_,_,name))=rules::model(r.lease) {c.hint=Some(name);}
            if extended {rules::classify(r,&mut c);}
        }
        c.icon_seed=icons::seed(if r.ip_conflict {""} else {r.lease},c.hint.is_some());
        if let Some(edits)=self.0.get(&k){for (i,v) in edits.iter().enumerate(){
            if let Some(x)=v {c.fields[i]=x.clone(); c.sources[i]="Владелец".into();}
        }}
        c
    }
}
#[test] fn overrides() {
    let mut reg=Registry::default();
    let r=Row{zone:"lan",mac:"02:00:00:00:00:01",ip:"192.0.2.1",uci:"reserved",lease:"dhcp",..Row::default()};
    let base=reg.card(&r,false);
    assert_eq!(base.fields[0],"reserved"); assert!(!base.present);
    for (i,s) in ["Мой","Linux","ПК"].iter().enumerate(){assert!(reg.edit(&r,i,Some(s)));}
    assert_eq!(reg.card(&r,false).fields,["Мой","Linux","ПК"]);
    for other in [Row{mac:"02:00:00:00:00:02",uci:"",..r.clone()},Row{zone:"guest",..r.clone()},Row{zone:"",..r.clone()},Row{ambiguous:true,..r.clone()}] {
        assert_eq!(reg.card(&other,false), Registry::default().card(&other,false));
        assert_ne!(reg.card(&other,false).fields[0],"Мой");
    }
    assert_eq!(reg.card(&Row{ip:"192.0.2.9",..r.clone()},false).fields[0],"Мой");
    for i in 0..3 {assert!(reg.edit(&r,i,None));}
    assert_eq!(reg.card(&r,false),base);
}#[test] fn evidence(){
    let r=Row{zone:"lan",mac:"02:00:00:00:00:01",vendor:"android-dhcp-12",prl:"1,3,6",..Row::default()};
    let reg=Registry::default();
    assert_eq!(reg.card(&r,false).fields[1],"");
    assert_eq!(reg.card(&r,true).fields,["","Android",""]);
    for vendor in ["","android-dhcp-","android-dhcp-12?","other"] {
        assert_eq!(reg.card(&Row{vendor,..r.clone()},true).fields[1],"");
    }
}
#[test] fn disputed_address_keeps_the_device_without_transferring_identity(){
    let lease="200 02:00:00:00:00:28 192.0.2.30 Anna-iPhone *";
    let seen="192.0.2.31 dev br-lan lladdr 02:00:00:00:00:28 REACHABLE";
    let rows=snapshot::collect_scoped(lease,seen,&["br-lan"],100,Some("br-lan"));
    assert_eq!(rows.len(),1);
    let reg=Registry::default();
    let c=reg.card(&rows[0],true);
    assert_eq!(c.fields,["","",""],"no DHCP name, no OS and no type cross the conflict");
    assert_eq!(c.icon_seed,"","no family or model identity from a disputed lease");
    assert!(c.hint.is_none());
    assert!(c.present,"a fresh neighbour still proves the device is on this segment");
    assert_eq!(icons::icon(&c),"❔");
    // The same evidence without the disagreement is used exactly as before.
    let agree_text=seen.replace(".31",".30");
    let agree=snapshot::collect_scoped(lease,&agree_text,&["br-lan"],100,Some("br-lan"));
    let ok=reg.card(&agree[0],false);
    assert_eq!((ok.fields[0].as_str(),ok.sources[0].as_str()),("Anna-iPhone","DHCP"));
    assert_eq!(reg.card(&agree[0],false).icon_seed,"phone");
    // A disputed lease that is the only evidence is never a connected device.
    let stale=seen.replace("REACHABLE","STALE");
    let quiet=snapshot::collect_scoped(lease,&stale,&["br-lan"],100,Some("br-lan"));
    assert!(!Registry::default().card(&quiet[0],false).present);
    // An owner label is bound to the MAC of this zone, so it survives verbatim.
    let mut reg=Registry::default();
    assert!(reg.edit(&quiet[0],0,Some("Телефон Анны")));
    let c=reg.card(&quiet[0],false);
    assert_eq!((c.fields[0].as_str(),c.sources[0].as_str()),("Телефон Анны","Владелец"));
    assert!(!c.present);
}
#[test] fn interface_placeholders_are_not_names(){
    let reg=Registry::default();
    let row=|lease| Row{zone:"lan",mac:"02:00:00:00:00:1a",ip:"192.0.2.20",lease,..Row::default()};
    for name in ["wlan0","WLAN0","wlo1","*","-","?","localhost","LocalHost","localhost.lan"] {
        let c=reg.card(&row(name),false);
        assert_eq!((c.fields[0].as_str(),c.sources[0].as_str()),("",""),"{name:?} is not a name");
    }
    for name in ["Anna-iPhone","wlan0-sensor","GPJ41","Кухня"] {
        assert_eq!(reg.card(&row(name),false).fields[0],name,"{name:?} is a real name");
    }
    // An owner label is deliberate: it is kept exactly as written.
    let mut reg=Registry::default();
    assert!(reg.edit(&row("wlan0"),0,Some("wlan0")));
    let c=reg.card(&row("wlan0"),false);
    assert_eq!((c.fields[0].as_str(),c.sources[0].as_str()),("wlan0","Владелец"));
}
#[test] fn score_before_edits(){
    // zone, true name, UCI, lease, option 60, true family, true physical class
    let cases=[["lan", "phone", "", "phone", "android-dhcp-12", "Android", "телефон"], ["lan", "pad", "pad", "", "android-dhcp-12", "Android", "планшет"], ["lan", "box", "", "", "", "Android", "приставка"], ["lan", "tv", "", "tv", "", "Tizen", "ТВ"], ["lan", "desk", "", "desk", "", "Windows", "ПК"], ["guest", "desk", "", "desk", "", "Linux", "ноутбук"]];
    for extended in [false,true] {
        let reg=Registry::default(); let mut score=[[0usize;3];3]; let mut keys=std::collections::BTreeSet::new();
        for (i,[zone,name,uci,lease,vendor,os,kind]) in cases.iter().copied().enumerate(){
            let mac=format!("02:00:00:00:00:{:02x}",i+1);
            let r=Row{zone,mac:&mac,uci,lease,vendor,prl:"1,3,6",..Row::default()};
            assert!(keys.insert(Registry::key(&r).unwrap()));
            let c=reg.card(&r,extended);
            for (j,truth) in [name,os,kind].iter().enumerate(){
                let got=&c.fields[j]; let col=if got.is_empty(){2}else if got==truth{0}else{1};score[j][col]+=1;
            }
            assert!(c.fields[2].is_empty());
        }
        println!("extended={extended} name/os/type correct/wrong/unknown {score:?}, unique={}",keys.len());
        assert_eq!(score[0],[5,0,1]); assert_eq!(score[1],if extended{[2,0,4]}else{[0,0,6]});
        assert_eq!(score[2],[0,0,6]);
    }
}
