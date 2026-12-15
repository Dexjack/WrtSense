// SPDX-License-Identifier: MIT
// Small bounded DNS response reader. No queries, TXT payloads or URL handling.
use std::net::Ipv4Addr;

fn u16be(b:&[u8], p:usize)->Option<usize>{
    Some(u16::from_be_bytes(b.get(p..p+2)?.try_into().ok()?) as usize)
}
fn name(b:&[u8], at:&mut usize)->Option<String>{
    let mut p=*at;
    let mut next=None;
    let mut out=String::new();
    for _ in 0..64 {
        let n=*b.get(p)? as usize;
        if n==0 { *at=next.unwrap_or(p+1); return Some(out); }
        if n>=192 {
            let dest=u16be(b,p)? & 0x3fff;
            if dest<12 || dest>=p {return None;}
            next.get_or_insert(p+2); p=dest; continue;
        }
        if n>63 || out.len()+n+1>254 {return None;}
        p+=1;
        let label=std::str::from_utf8(b.get(p..p+n)?).ok()?;
        if label.contains('.') || label.chars().any(char::is_control) {return None;}
        if !out.is_empty(){out.push('.');}
        out.push_str(label);p+=n;
    }
    None
}
// Returns owner, kind (A, PTR, SRV port), value, TTL. IPv4 transport only.
pub fn parse(b:&[u8],peer:Ipv4Addr)->Option<Vec<(String,String,String,u32)>>{
    if b.len()>4096 || u16be(b,0)?!=0 || u16be(b,2)?!=0x8400 {return None;}
    let q=u16be(b,4)?;let count=u16be(b,6)?+u16be(b,8)?+u16be(b,10)?;
    if q>8 || count>64 {return None;}
    let mut pos=12;
    for _ in 0..q {name(b,&mut pos)?;pos+=4;}
    let mut records=Vec::new();
    for _ in 0..count {
        let owner=name(b,&mut pos)?;
        let kind=u16be(b,pos)?;
        let class=u16be(b,pos+2)? & 0x7fff;
        let ttl=u32::from_be_bytes(b.get(pos+4..pos+8)?.try_into().ok()?).min(120);
        let len=u16be(b,pos+8)?;pos+=10;
        let end=pos+len;
        let payload=b.get(pos..end)?;
        if class==1 && owner.to_ascii_lowercase().ends_with(".local") {
            let mut cursor=pos;
            let data=match kind {
                1 if payload==peer.octets()=>Some(("A".to_string(),peer.to_string())),
                12|33=>{
                    let tag=if kind==33 {
                        let port=u16be(payload,4)?;if port==0{return None;}
                        cursor+=6;port.to_string()
                    }else{"PTR".to_string()};
                    let target=name(b,&mut cursor)?;
                    if cursor!=end {return None;}
                    Some((tag,target))
                },
                _=>None,
            };
            if let Some((tag,value))=data {records.push((owner,tag,value,ttl));}
        }
        pos=end;
    }
    (pos==b.len()).then_some(records)
}
#[test]
fn reject_truncation_and_bad_pointers(){
    let ip=Ipv4Addr::new(192,0,2,9);
    let raw=b"\0\0\x84\0\0\0\0\x01\0\0\0\0\x01a\x05local\0\0\x01\x80\x01\0\0\0\x78\0\x04\xc0\0\x02\x09";
    assert_eq!(parse(raw,ip).unwrap().len(),1);
    for n in 0..raw.len(){assert!(parse(&raw[..n],ip).is_none());}
    assert!(parse(raw,Ipv4Addr::LOCALHOST).unwrap().is_empty());
    for ptr in [0,11,12,13,255]{let mut b=raw.to_vec();b[12]=192;b[13]=ptr;assert!(parse(&b,ip).is_none());}
}
