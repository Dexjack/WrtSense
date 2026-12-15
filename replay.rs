use super::*;
// Synthetic replay only. Window in seconds, not a production retention policy.
fn attach<'a>(r:&mut Row<'a>,events:&'a str,now:u64){
    r.vendor="";r.prl="";
    for line in events.lines(){
        let fields:Vec<_>=line.splitn(6,' ').collect();
        let [stamp,zone,mac,ip,prl,vendor]=fields.as_slice() else {continue};
        let Ok(at)=stamp.parse::<u64>() else {continue};
        if at>now || now-at>300 || *zone!=r.zone || *ip!=r.ip || !mac.eq_ignore_ascii_case(r.mac){continue;}
        if matches!(*vendor,""|"-"){continue;}
        if !r.vendor.is_empty() && *vendor!=r.vendor {r.vendor="";r.prl="";return;}
        r.vendor=vendor;r.prl=if *prl=="-" {""}else{prl};
    }
}
#[cfg(not(test))]
pub(super) fn main()->std::io::Result<()> {
    use std::{env,fs,io};
    let args:Vec<_>=env::args().skip(1).collect();
    if !(4..=5).contains(&args.len()){return Err(io::Error::new(io::ErrorKind::InvalidInput,
        "usage: pilot TIME LAN[,LAN] LEASES NEIGHBORS [EVENTS]"));}
    let now=args[0].parse().map_err(|_|io::Error::new(io::ErrorKind::InvalidInput,"TIME"))?;
    let zones:Vec<_>=args[1].split(',').collect();
    let leases=fs::read_to_string(&args[2])?;
    let neighbors=fs::read_to_string(&args[3])?;
    let events=args.get(4).map(fs::read_to_string).transpose()?.unwrap_or_default();
    let reg=Registry::default();
    let vendors=env::var_os("WRTHOME_VENDOR_DB").and_then(|path| {
        vendor::VendorDb::open(path).map_err(|e|eprintln!("Справочник недоступен: {e}")).ok()
    });
    let rows=match env::var("WRTHOME_LEASE_ZONE") {
        Ok(ref zone)=>{
            if !zones.contains(&zone.as_str()){return Err(io::Error::new(io::ErrorKind::InvalidInput,"unknown lease zone"));}
            // Process the scoped file only if the corresponding segment is selected.
            let zone=zones.iter().copied().find(|z|z==zone).unwrap();
            snapshot::collect_scoped(&leases,&neighbors,&zones,now,Some(zone))
        }
        Err(_)=>snapshot::collect(&leases,&neighbors,&zones,now),
    };
    for mut row in rows {
        attach(&mut row,&events,now);
        let card=reg.card(&row,args.len()==5);
        let name=if card.fields[0].is_empty(){"Неизвестное устройство"}else{&card.fields[0]};
        println!("{}  {} · {}",icons::icon(&card),name,row.ip);
        if env::var("WRTHOME_DETAILS").as_deref()!=Ok("1"){continue;}
        for (i,label) in ["Название","ОС","Тип"].iter().enumerate(){
            let val=&card.fields[i];
            if val.is_empty(){println!("{label}: {}",if i==0{"Неизвестное устройство"}else{"Не определено"});}
            else {println!("{label}: {val} ({})",card.sources[i]);}
        }
        if let Some(name)=card.hint {println!("Возможная модель: {name} (код в аренде DHCP)");}
        if let Some(db)=&vendors {
            match db.lookup(row.mac) {
                Ok(Some((kind,name)))=>println!("Владелец MAC-префикса ({kind}): {name}"),
                Ok(None)=>(),
                Err(e)=>eprintln!("Ошибка справочника: {e}"),
            }
        }
        println!();
    }
    Ok(())
}
#[test] fn replay_event(){
    let mut r=Row{zone:"lan",mac:"02:01:02:03:04:05",ip:"192.0.2.3",lease:"SM-X700",..Row::default()};
    let ev="99 lan 02:01:02:03:04:05 192.0.2.3 1,3,6 android-dhcp-12";
    for wrong in [ev.replace("lan","guest"),ev.replace(":05",":04"),ev.replace(".3 ",".5 "),ev.replace("99","101")] {
        let mut copy=r.clone();attach(&mut copy,&wrong,100);assert!(copy.vendor.is_empty());
    }
    let conflict=format!("{ev}\n{}",ev.replace("android-dhcp-12","MSFT 5.0"));
    let mut copy=r.clone();attach(&mut copy,&conflict,100);assert!(copy.vendor.is_empty());
    let reg=Registry::default();attach(&mut r,ev,100);
    assert_eq!(reg.card(&r,true).fields,["SM-X700","Android","Планшет"]);
    attach(&mut r,ev,500);assert!(r.vendor.is_empty());
}
