// SPDX-License-Identifier: MIT
// Linux/OpenWrt. Opt-in, IPv4 only. Never send queries or follow service URLs.
use super::{mdns,namecache,wire,Key};
use std::{collections::BTreeMap,fs,io::{self,Write},net::{Ipv4Addr,UdpSocket},os::unix::{fs::{MetadataExt,OpenOptionsExt},io::AsRawFd},path::{Path,PathBuf},time::{Instant,Duration}};
extern "C" {
    fn setsockopt(fd:i32,level:i32,key:i32,data:*const u8,len:u32)->i32;
    fn geteuid()->u32;
}
pub fn ram()->Option<PathBuf>{
    let path=PathBuf::from(std::env::var_os("WRTSENSE_RAM")?);
    let meta=path.symlink_metadata().ok()?;
    if !meta.is_dir() || meta.mode()&0o777!=0o700 || meta.uid()!=unsafe{geteuid()} || !path.is_absolute()
        || path.canonicalize().ok()?!=path || !path.starts_with(std::env::temp_dir()){return None;}
    Some(path)
}
pub fn enabled()->bool {std::env::var("WRTSENSE_MDNS").as_deref()==Ok("1")}
fn socket()->io::Result<UdpSocket>{
    let group=Ipv4Addr::new(224,0,0,251);
    let dev=b"br-lan\0";
    // Bind only the multicast address; a conflicting listener is not displaced.
    let sock=UdpSocket::bind((group,5353))?;
    let opt=|level,key,v:&[u8]| {
        // Linux consumes the slice synchronously. fd stays owned by sock.
        if unsafe{setsockopt(sock.as_raw_fd(),level,key,v.as_ptr(),v.len() as u32)}!=0 {
            return Err(io::Error::last_os_error());
        } Ok(())
    };
    opt(1,25,dev)?; // SO_BINDTODEVICE
    let addr=std::process::Command::new("/sbin/ip").args(["-4","addr","show","dev","br-lan"]).output()?;
    let local=String::from_utf8_lossy(&addr.stdout).lines().find_map(|line|{
        let mut f=line.split_whitespace();
        if f.next()? != "inet" {return None;}
        f.next()?.split_once('/')?.0.parse::<Ipv4Addr>().ok()
    }).ok_or(io::ErrorKind::AddrNotAvailable)?;
    sock.join_multicast_v4(&group,&local)?;
    sock.set_read_timeout(Some(Duration::from_millis(500)))?;
    Ok(sock)
}
fn publish(root:&Path,target:&str,lines:&[String])->io::Result<()>{
    let tmp=root.join(format!(".mdns-{}",std::process::id()));
    let mut file=fs::OpenOptions::new().create_new(true).write(true).mode(0o600).open(&tmp)?;
    let result=file.write_all(lines.join("\n").as_bytes()).and_then(|_|fs::rename(&tmp,root.join(target)));
    if result.is_err(){let _=fs::remove_file(tmp);}result
}
pub fn listen()->io::Result<()>{
    let root=ram().filter(|_|enabled()).ok_or(io::ErrorKind::PermissionDenied)?;
    let socket=socket()?;
    let mut buf=[0u8;4097];
    let mut entries:Vec<(u64,String)>=Vec::new();
    let mut dirty=false;let mut rate=0;let mut last=Instant::now();
    publish(&root,"mdns.tsv",&[])?;
    loop {
        if last.elapsed()>=Duration::from_millis(500){
            last=Instant::now();rate=0;
            if !entries.is_empty(){
                let Some(t)=namecache::boot_secs_now() else{continue};
                dirty|=entries.iter().any(|(until,_)|*until<=t.as_secs());
                entries.retain(|(until,_)|*until>t.as_secs());
            }
            if dirty {publish(&root,"mdns.tsv",&entries.iter().map(|(_,s)|s.clone()).collect::<Vec<_>>())?;dirty=false;}
        }
        if rate>=32 {std::thread::sleep(Duration::from_millis(50));continue;}
        let (n,from)=match socket.recv_from(&mut buf){
            Ok(v)=>v,Err(e) if matches!(e.kind(),io::ErrorKind::WouldBlock|io::ErrorKind::TimedOut|io::ErrorKind::Interrupted)=>continue,
            Err(e)=>return Err(e),
        };
        rate+=1;
        if from.port()!=5353 {continue;}
        let std::net::IpAddr::V4(peer)=from.ip() else{continue};
        let Some(records)=wire::parse(&buf[..n],peer) else{continue};
        if records.is_empty(){continue;}
        // Pin at reception and compare again against a REACHABLE neighbour at display time.
        let ip=peer.to_string();let table=fs::read_to_string("/proc/net/arp").unwrap_or_default();
        let mut owners=table.lines().filter_map(|line|{
            let f:Vec<_>=line.split_whitespace().collect();
            (f.len()==6 && f[0]==ip && f[2]=="0x2" && f[5]=="br-lan").then(||f[3])
        });
        let Some(mac)=owners.next() else{continue};if owners.next().is_some(){continue;}
        let Some(t)=namecache::boot_secs_now() else{continue};let t=t.as_secs();
        for (owner,tag,value,ttl) in records {
            let key=format!("{mac}\t{ip}\t{owner}\t{tag}\t{value}\t");
            entries.retain(|(_,s)|!s.starts_with(&key));
            if ttl!=0 {
                if entries.len()>=96 {entries.remove(0);}
                entries.push((t+ttl as u64,format!("{key}{t}\t{ttl}")));
            }
            dirty=true;
        }
    }
}

pub fn hints(dir:&Path,neighbors:&str,zone:&str,now:u64)->BTreeMap<Key,mdns::Hint>{
    let none=BTreeMap::new();
    if !enabled() || zone!="br-lan" {return none;}
    let path=dir.join("mdns.tsv");
    if !path.symlink_metadata().is_ok_and(|m|m.is_file()&&m.len()<=65536){return none;}
    let Ok(data)=fs::read_to_string(path) else{return none};
    // Only replay a previously verified A record, never new data from a stale row.
    // Each line includes the original MAC, IP, hostname, receive time and TTL.
    let memo=dir.join("confirmed.tsv");
    let old=if memo.symlink_metadata().is_ok_and(|m|m.is_file()&&m.len()<=65536){
        fs::read_to_string(&memo).unwrap_or_default()
    }else{String::new()};
    let mut bindings=Vec::new();
    for line in neighbors.lines(){
        let f:Vec<_>=line.split_whitespace().collect();
        if let [ip,"dev",dev,"lladdr",mac,rest @ ..]=f.as_slice(){
            if *dev==zone && matches!(rest.last(),Some(&("REACHABLE"|"STALE"|"DELAY"|"PROBE"))) {
                bindings.push(mdns::Binding{zone,mac,ip,fresh:rest.last()==Some(&"REACHABLE"),ambiguous:false});
            }
        }
    }
    let mut records=Vec::new();
    let mut accepted=Vec::new();
    let mut verified=Vec::new();
    for line in data.lines().take(96){
        let fields:Vec<_>=line.split('\t').collect();
        let [mac,ip,name,tag,value,seen,ttl]=fields.as_slice() else{continue};
        let mut owners=bindings.iter().filter(|b|b.ip==*ip);
        let Some(binding)=owners.next() else{continue};
        if owners.next().is_some() || !binding.mac.eq_ignore_ascii_case(mac){continue;}
        if !binding.fresh {
            if *tag!="A" || !old.lines().any(|v|v==line){continue;}
            // A second name from the same peer invalidates the remembered name.
            if data.lines().any(|other|{
                let mut f=other.split('\t');
                f.next()==Some(*mac) && f.next()==Some(*ip) && f.next()!=Some(*name) && f.next()==Some("A")
            }) {continue;}
        }
        let (Ok(seen),Ok(ttl))=(seen.parse::<u64>(),ttl.parse::<u32>()) else{continue};
        let data=match *tag{"A"=>mdns::Data::Addr(value),"PTR"=>mdns::Data::Name(value),
            _=>if let Ok(port)=tag.parse(){mdns::Data::Srv{port,target:value}}else{continue}};
        if !binding.fresh && seen.saturating_add(ttl.min(120) as u64)<=now {continue;}
        verified.push(mdns::Binding{fresh:true,..*binding});
        if *tag=="A" {accepted.push((line,*mac,*name));}
        records.push(mdns::Record{zone,name,data,ttl:ttl.min(120),seen,responder:ip});
    }
    let hints=mdns::derive(&records,&verified,now);
    if std::env::var_os("WRTSENSE_READONLY").is_none(){
        let next:Vec<_>=accepted.into_iter().filter_map(|(line,mac,name)|{
            let host=hints.get(&(zone.to_owned(),mac.to_ascii_lowercase()))?.hostname.as_ref()?;
            (name.trim_end_matches('.').to_lowercase()==format!("{host}.local")).then(||line.to_owned())
        }).collect();
        if next.join("\n")!=old {let _=publish(dir,"confirmed.tsv",&next);}
    }
    hints
}
