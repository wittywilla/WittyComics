// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
#![allow(missing_docs)]

//! The tests that run archives in the child process: the worker binary of this crate.

mod common;

use common::*;
use std::path::PathBuf;
use std::time::Duration;
use witty_comic::worker::{list_in_child, unpack_in_child};
use witty_comic::{Cancel, Error, Runner, Want, list_path};

fn exe() -> PathBuf {
    PathBuf::from(env!("CARGO_BIN_EXE_witty-comic-worker"))
}

const NO_CANCEL: fn() -> Cancel = Cancel::new;

fn list(p: &std::path::Path) -> Result<witty_comic::Listing, Error> {
    list_in_child(&exe(), p, 0, &NO_CANCEL())
}

#[test]
fn the_child_lists_what_this_process_would() {
    for n in ["cart.7z", "cart.rar", "disc-solid.7z", "disc-nested.7z", "split.part1.rar", "cart.tar.bz2", "link.7z"] {
        let p = fixture(n);
        assert_eq!(list(&p).unwrap(), list_path(&p, 0).unwrap(), "{n}");
    }
}

/// A header that claims billions of files makes the decoder ask for more memory than exists,
/// which ends a program outright. That must only ever end a worker.
#[test]
fn an_archive_that_kills_the_worker_only_kills_the_worker() {
    let d = tmp();
    // A start header with a valid checksum around a next header that promises 4 billion files.
    let mut next = vec![0x01u8, 0x05, 0xff];
    next.extend_from_slice(&0xffff_fff0u64.to_le_bytes());
    let mut start = [0u8; 20];
    start[8..16].copy_from_slice(&(next.len() as u64).to_le_bytes());
    start[16..20].copy_from_slice(&crc32fast::hash(&next).to_le_bytes());
    let mut b = vec![b'7', b'z', 0xbc, 0xaf, 0x27, 0x1c, 0, 4];
    b.extend_from_slice(&crc32fast::hash(&start).to_le_bytes());
    b.extend_from_slice(&start);
    b.extend_from_slice(&next);
    let bad = write(&d.path().join("bad.7z"), &b);
    // Either the decoder says it's impossible, or it asks for too much and the worker ends.
    // Either way it's a damaged archive, and only that.
    let e = list(&bad).unwrap_err();
    assert_eq!(e.code(), "damaged", "{e:?}");
    let got = list(&fixture("cart.7z")).expect("the next archive should work");
    assert_eq!(got.entries.len(), 2);
}

#[test]
fn the_worker_survives_rubbish_and_works_through_many() {
    let d = tmp();
    let rubbish = write(&d.path().join("rubbish.7z"), b"not an archive at all");
    let empty = write(&d.path().join("empty.rar"), b"");
    for _ in 0..3 {
        let e = list(&rubbish).unwrap_err();
        assert!(e == Error::Damaged && !e.transient(), "rubbish: {e:?}");
        assert_eq!(list(&empty).unwrap_err(), Error::Damaged);
        assert!(list(&d.path().join("missing.7z")).is_err());
        list(&fixture("cart.rar")).unwrap();
    }
}

/// Every kind of compression unpacks through the child.
#[test]
fn every_compression_unpacks() {
    let d = tmp();
    let page = png(1);
    let tar = tar_bytes(&[tf("Page.png", &page)]);
    let all: Vec<(&str, Vec<u8>)> = vec![
        ("a.png.xz", xz_bytes(&page)),
        ("a.tar.xz", xz_bytes(&tar)),
        ("a.txz", xz_bytes(&tar)),
        ("b.png.zst", zst_bytes(&page)),
        ("b.tar.zst", zst_bytes(&tar)),
        ("b.tzst", zst_bytes(&tar)),
        ("c.tar", tar.clone()),
        ("c.tar.gz", gz_bytes(&tar, "")),
        ("d.tar.bz2", bz_bytes(&tar)),
        ("d.png.bz2", bz_bytes(&page)),
    ];
    for (name, data) in all {
        let p = write(&d.path().join(name), &data);
        let l = list(&p).unwrap_or_else(|e| panic!("{name}: {e:?}"));
        assert_eq!(l.entries.len(), 1, "{name}");
        let out = tmp();
        let want = [Want { name: l.entries[0].name.clone(), out: "00001.png".into() }];
        unpack_in_child(&exe(), &p, out.path(), &want, 1 << 20, Duration::from_secs(60), &NO_CANCEL())
            .unwrap_or_else(|e| panic!("{name}: {e:?}"));
        assert_eq!(std::fs::read(out.path().join("00001.png")).unwrap(), page, "{name}");
    }
    // A bomb stops at the limit however it was packed.
    let bomb = write(&d.path().join("bomb.png.zst"), &zst_bytes(&vec![0u8; 8 << 20]));
    let out = tmp();
    let want = [Want { name: "bomb.png".into(), out: "00001.png".into() }];
    let e = unpack_in_child(&exe(), &bomb, out.path(), &want, 1 << 20, Duration::from_secs(60), &NO_CANCEL()).unwrap_err();
    assert_eq!(e, Error::TooBig);
}

#[test]
fn the_child_unpacks_rar_and_7z() {
    for (n, name) in
        [("cart.rar", "readme.txt"), ("cart-solid.rar", "readme.txt"), ("disc-solid.7z", "Game.cue"), ("split.part1.rar", "Game.sfc")]
    {
        let out = tmp();
        let want = [Want { name: name.into(), out: "00001.bin".into() }];
        let got = unpack_in_child(&exe(), &fixture(n), out.path(), &want, 1 << 30, Duration::from_secs(60), &NO_CANCEL())
            .unwrap_or_else(|e| panic!("{n}: {e:?}"));
        assert_eq!(got.len(), 1);
        assert_eq!(std::fs::metadata(out.path().join("00001.bin")).unwrap().len(), got[0].size, "{n}");
    }
}

/// A stopped unpack stops its worker and says so.
#[test]
fn cancelled_unpack_stops() {
    let d = tmp();
    let big: Vec<u8> = (0..(64u64 << 20)).map(|i| (i.wrapping_mul(2_654_435_761) >> 13) as u8).collect();
    let p = write(&d.path().join("big.tar"), &tar_bytes(&[tf("big.png", &big)]));
    let cancel = Cancel::new();
    cancel.cancel();
    let want = [Want { name: "big.png".into(), out: "00001.png".into() }];
    let e = unpack_in_child(&exe(), &p, tmp().path(), &want, 1 << 30, Duration::from_secs(60), &cancel).unwrap_err();
    assert_eq!(e, Error::Cancelled);
}

#[test]
fn a_child_that_takes_too_long_is_killed() {
    let d = tmp();
    let big: Vec<u8> = (0..(64u64 << 20)).map(|i| (i.wrapping_mul(2_654_435_761) >> 13) as u8).collect();
    let p = write(&d.path().join("big.tar.gz"), &gz_bytes(&tar_bytes(&[tf("big.png", &big)]), ""));
    let want = [Want { name: "big.png".into(), out: "00001.png".into() }];
    let e = unpack_in_child(&exe(), &p, tmp().path(), &want, 1 << 30, Duration::from_millis(1), &NO_CANCEL()).unwrap_err();
    assert_eq!(e, Error::TimedOut);
}

#[test]
fn a_missing_worker_is_unavailable() {
    let e = list_in_child(std::path::Path::new("/nonexistent/worker"), &fixture("cart.7z"), 0, &NO_CANCEL()).unwrap_err();
    assert_eq!(e, Error::Unavailable);
}

#[test]
fn runner_child_gives_comic_pages() {
    let d = tmp();
    let tar = tar_bytes(&[tf("p2.png", &png(2)), tf("p1.png", &png(1))]);
    let p = write(&d.path().join("c.cbt"), &tar);
    let cancel = Cancel::new();
    let c = witty_comic::UnpackedComic::open(&p, "k", &d.path().join("cache"), Runner::Child { exe: exe() }, &cancel).unwrap();
    assert_eq!(c.pages(), ["p1.png", "p2.png"]);
    assert_eq!(c.page(1, &cancel).unwrap().bytes, png(2));
}
