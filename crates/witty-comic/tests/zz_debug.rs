#![allow(missing_docs)]
mod common;
use common::*;
use std::io::Read;
#[test]
fn dbg() {
    let t = tar_bytes(&[tf("Game.sfc", b"rom")]);
    println!("tar len {}", t.len());
    let mut a = tar::Archive::new(std::io::Cursor::new(t.clone()));
    for e in a.entries().unwrap() {
        match e {
            Ok(e) => println!("entry {:?} size {} type {:?}", e.path(), e.size(), e.header().entry_type()),
            Err(e) => println!("ERR {e:?}"),
        }
    }
    let g = gz_bytes(b"rom", "");
    let mut z = flate2::read::MultiGzDecoder::new(std::io::BufReader::new(&g[..]));
    let mut v = vec![0u8; 100];
    println!("gz read {:?}", z.read(&mut v));
    println!("gz hdr {:?}", z.header().map(|h| h.filename().map(|f| f.to_vec())));
    let mut z = flate2::read::MultiGzDecoder::new(std::io::BufReader::new(&g[..]));
    let mut out = Vec::new();
    println!("gz all {:?}", z.read_to_end(&mut out));
}
