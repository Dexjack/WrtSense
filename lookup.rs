// SPDX-License-Identifier: MIT
mod vendor;
use std::{io::{self,BufRead,Write},time::Instant};
fn main()->Result<(),Box<dyn std::error::Error>> {
    let mut args=std::env::args().skip(1);
    let db=vendor::VendorDb::open(args.next().ok_or("lookup DB [--bench]")?)?;
    if args.next().as_deref()==Some("--bench") {
        let probes=["00:11:22:34:56:78","00:55:da:01:23:45","00:1b:c5:00:01:23","fc:ff:ff:fe:ab:cd"];
        for p in probes { eprintln!("{:?}",db.lookup(p)?); }
        let before=Instant::now();
        let mut hits=0;
        let n=100_000;
        for i in 0..n { hits+=db.lookup(probes[i%probes.len()])?.is_some() as usize; }
        eprintln!("lookups={n} hits={hits} mean_us={:.3}",before.elapsed().as_secs_f64()*1e6/n as f64);
    } else {
        let mut out=io::BufWriter::new(io::stdout().lock());
        for line in io::stdin().lock().lines(){
            match db.lookup(&line?)? {
                Some((kind,name))=>writeln!(out,"{kind}\t{name}")?,
                None=>writeln!(out,"-")?,
            }
        }
        out.flush()?;
    }
    Ok(())
}
