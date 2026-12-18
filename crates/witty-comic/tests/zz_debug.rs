#![allow(missing_docs)]
mod common;
use common::*;
#[test]
fn dbg() {
    let d = tmp();
    let t = tar_bytes(&[tf("Game.sfc", b"rom")]);
    let p = write(&d.path().join("a.tar"), &t);
    println!("sniff {:?}", witty_comic::sniff(&t[..512], "a.tar"));
    println!("list {:?}", witty_comic::list_path(&p, 0));
    let g = write(&d.path().join("b.sfc.gz"), &gz_bytes(b"rom", ""));
    println!("sniff {:?}", witty_comic::sniff(&std::fs::read(&g).unwrap(), "b.sfc.gz"));
    println!("list {:?}", witty_comic::list_path(&g, 0));
}
