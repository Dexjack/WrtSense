// SPDX-License-Identifier: MIT
use std::{collections::BTreeMap, fs};

// Snapshot contract: one record per line, first three fields unquoted.
fn organization(rest: &str) -> Option<String> {
    if let Some(s) = rest.strip_prefix('"') {
        let mut name = String::new();
        let mut chars = s.chars();
        while let Some(c) = chars.next() {
            if c != '"' { name.push(c); continue; }
            match chars.next()? {
                ',' => return Some(name), '"' => name.push('"'), _ => return None,
            }
        }
        None
    } else { Some(rest.split_once(',')?.0.to_owned()) }
}

fn compile(csv: &str) -> Result<Vec<u8>, String> {
    let mut lines = csv.lines();
    if lines.next() != Some("mac_prefix,mask_bits,block_type,organization,address,country") {
        return Err("unexpected schema".into());
    }
    let mut entries = BTreeMap::new();
    for (n,line) in lines.enumerate() {
        let err = || format!("invalid record at line {}", n+2);
        let mut fields = line.splitn(4, ',');
        let prefix = fields.next().ok_or_else(err)?;
        let (kind,bytes) = match (fields.next(),fields.next()) {
            (Some("24"), Some("CID")) => continue,
            (Some("24"), Some("MA-L")) => (0,3),
            (Some("28"), Some("MA-M")) => (1,4),
            (Some("36"), Some("MA-S")) => (2,5),
            (Some("36"), Some("IAB")) => (3,5),
            _ => return Err(err()),
        };
        let mut key = 0u64;
        if prefix.split(':').count()!=bytes {return Err(err());}
        for part in prefix.split(':') {
            if part.len()!=2 || !part.bytes().all(|b| b.is_ascii_hexdigit()) {return Err(err());}
            key = key<<8 | u64::from_str_radix(part,16).map_err(|_|err())?;
        }
        key <<= (5-bytes)*8;
        if key & ((1u64 << (40-[24,28,36,36][kind]))-1) != 0 {return Err(err());}
        if (key>>32)&3 != 0 {continue;}
        let name = organization(fields.next().ok_or_else(err)?).ok_or_else(err)?;
        if name.trim().is_empty() || name.len()>255 || name.chars().any(char::is_control) {return Err(err());}
        let bits = [24,28,36,36][kind];
        if entries.insert((bits,key>>4),(kind,name)).is_some() {return Err(err());}
    }
    if entries.is_empty() {return Err("empty index".into());}
    let mut data = b"WVO1".to_vec();
    for bits in [24,28,36] {
        let count = entries.range((bits,0)..=(bits,u64::MAX)).count();
        data.extend((count as u32).to_le_bytes());
    }
    let mut offsets = BTreeMap::new();
    let mut pool = Vec::new();
    for ((_,prefix),(kind,name)) in entries {
        let offset = *offsets.entry(name.clone()).or_insert_with(|| {
            let pos = pool.len() as u64;
            pool.push(name.len() as u8);
            pool.extend(name.as_bytes()); pos
        });
        if offset >= 1<<26 {return Err("name pool overflow".into());}
        data.extend((prefix<<28 | (kind as u64)<<26 | offset).to_le_bytes());
    }
    eprintln!("prefixes={} names={}",(data.len()-16)/8,offsets.len());
    data.extend(pool); Ok(data)
}
fn main() -> Result<(),Box<dyn std::error::Error>> {
    let [input,output]:[String;2]=std::env::args().skip(1).collect::<Vec<_>>().try_into().map_err(|_|"build_db INPUT OUTPUT")?;
    fs::write(output,compile(&fs::read_to_string(input)?)?)?; Ok(())
}
#[test]
fn compact(){
 let header="mac_prefix,mask_bits,block_type,organization,address,country\n";
 let one="00:11:22:30,28,MA-M,\"Foo, Inc\",x,y\n";
 let cid="02:00:00,24,CID,Org,x,y\n";
 let data=compile(&format!("{header}{one}{cid}")).unwrap();
 assert_eq!(&data[24..],b"\x08Foo, Inc");
 assert!(compile(&format!("{header}{one}{one}")).is_err());
 assert!(compile(&format!("{header}{}",one.replace(":30",":31"))).is_err());
}
