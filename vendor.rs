// SPDX-License-Identifier: MIT
use std::{fs::File,io::{Error,ErrorKind,Result},os::unix::fs::FileExt,path::Path};

pub struct VendorDb { file:File, counts:[u32;3], pool:u64 }
fn invalid()->Error { Error::new(ErrorKind::InvalidData,"invalid WVO1 database") }
impl VendorDb {
    pub fn open(path:impl AsRef<Path>)->Result<Self>{
        let file=File::open(path)?;
        let mut h=[0;16];
        file.read_exact_at(&mut h,0)?;
        if &h[..4]!=b"WVO1" {return Err(invalid());}
        let counts=std::array::from_fn(|i|u32::from_le_bytes(h[4+i*4..8+i*4].try_into().unwrap()));
        let pool=16+counts.iter().map(|&x|x as u64*8).sum::<u64>();
        if pool>=file.metadata()?.len(){return Err(invalid());}
        Ok(Self{file,counts,pool})
    }
    pub fn lookup(&self,mac:&str)->Result<Option<(&'static str,String)>>{
        let mut addr=0u64;
        if mac.len()!=17{return Ok(None);}
        for p in mac.split(':') {
            if p.len()!=2 || !p.bytes().all(|b|b.is_ascii_hexdigit()) {return Ok(None);}
            addr=addr<<8 | u64::from_str_radix(p,16).unwrap();
        }
        if addr==0 || (addr>>40)&3!=0 {return Ok(None);}
        let mut end=self.pool;
        for (i,bits) in [(2,36),(1,28),(0,24)] {
            let mut hi=self.counts[i] as u64;
            end-=hi*8;
            let key=(addr>>(48-bits))<<(36-bits);
            let mut lo=0;
            while lo<hi {
                let mid=(lo+hi)/2;
                let mut bytes=[0;8];
                self.file.read_exact_at(&mut bytes,end+mid*8)?;
                let record=u64::from_le_bytes(bytes);
                if record>>28<key {lo=mid+1;continue;}
                if record>>28>key {hi=mid;continue;}
                let kind=((record>>26)&3) as usize;
                if i!=kind.min(2) {return Err(invalid());}
                let pos=self.pool+(record&0x3ffffff);
                let mut len=[0];
                self.file.read_exact_at(&mut len,pos)?;
                let mut buf=vec![0;len[0] as usize];
                self.file.read_exact_at(&mut buf,pos+1)?;
                let name=String::from_utf8(buf).map_err(|_|invalid())?;
                if name.is_empty() || name.chars().any(char::is_control){return Err(invalid());}
                return Ok(Some((["MA-L","MA-M","MA-S","IAB"][kind],name)));
            }
        }
        Ok(None)
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn longest_prefix() {
        let mut b=b"WVO1".to_vec();
        for _ in 0..3 { b.extend(1u32.to_le_bytes()); }
        for v in [0x0011220000000000u64,0x0011223004000002,0x0011223458000004] { b.extend(v.to_le_bytes()); }
        b.extend(b"\x01A\x01B\x01C");
        let p=std::env::temp_dir().join(format!("wrt-test-{}",std::process::id()));
        std::fs::write(&p,&b).unwrap();
        let db=VendorDb::open(&p).unwrap();
        std::fs::remove_file(p).unwrap();
        for (mac,name) in [("00:11:22:34:5F:01","C"),("00:11:22:34:60:01","B"),("00:11:22:40:00:00","A")] {
            assert_eq!(db.lookup(mac).unwrap().unwrap().1,name);
        }
        for mac in ["02:11:22:34:5f:01","01:11:22:34:5f:01","00:00:00:00:00:00","bad","00:22:22:34:5f:01"] {
            assert!(db.lookup(mac).unwrap().is_none());
        }
    }
}
