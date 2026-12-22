// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
#![allow(missing_docs)]

//! Archive tests that run in this process.
//! The ones that need the child process are in child.rs.

mod common;

use common::*;
use std::fs;
use witty_comic::{Error, MAX_ENTRIES, MAX_UNPACKED, Want, clean_name, list_path, unpack_path};

fn names(p: &std::path::Path) -> String {
    join(&entry_names(&list_path(p, 0).unwrap_or_else(|e| panic!("{}: {e:?}", p.display()))))
}

#[test]
fn lists_every_format() {
    let d = tmp();
    let dir = d.path();
    let zp = write(&dir.join("a.zip"), &zip_bytes(&[zf("Game.sfc", b"rom"), zf("sub/", b""), zf("__MACOSX/._Game.sfc", b"x")]));
    let tar_data = tar_bytes(&[tf("Game.sfc", b"rom"), TarFile { name: "folder", data: b"", kind: tar::EntryType::Directory, link: "" }]);
    let cases: Vec<(std::path::PathBuf, &str)> = vec![
        (fixture("cart.7z"), "Game (USA).sfc | readme.txt"),
        (fixture("cart.rar"), "Game (USA).sfc | readme.txt"),
        (fixture("cart-solid.rar"), "Game (USA).sfc | readme.txt"),
        (fixture("disc-solid.7z"), "Game (Track 1).bin | Game (Track 2).bin | Game.cue | readme.txt"),
        (fixture("disc-nested.7z"), "inner/Game (Track 1).bin | inner/Game (Track 2).bin | inner/Game.cue"),
        (fixture("split.part1.rar"), "Game.sfc"),
        (zp, "Game.sfc"),
        (write(&dir.join("a.tar"), &tar_data), "Game.sfc"),
        (write(&dir.join("a.tar.gz"), &gz_bytes(&tar_data, "")), "Game.sfc"),
        (write(&dir.join("a.tgz"), &gz_bytes(&tar_data, "")), "Game.sfc"),
        (write(&dir.join("b.sfc.gz"), &gz_bytes(b"rom", "")), "b.sfc"),
        (write(&dir.join("c.gz"), &gz_bytes(b"rom", "../../inner.smc")), "c.smc"),
        (fixture("cart.tar.bz2"), "Game.sfc"),
        (fixture("single.sfc.bz2"), "single.sfc"),
    ];
    for (p, want) in cases {
        assert_eq!(names(&p), want, "{}", p.display());
    }
}

/// A small file must cost little to read, however it was compressed: this runs on servers with
/// very little memory: the decoders are made with the memory limits in lib.rs and the child has its
/// own, so this checks that small files of every kind read back whole.
#[test]
fn small_files_take_little_memory() {
    let d = tmp();
    let rom = b"the game".repeat(1024);
    for (name, data) in [("a.gz", gz_bytes(&rom, "")), ("a.xz", xz_bytes(&rom)), ("a.zst", zst_bytes(&rom)), ("a.bz2", bz_bytes(&rom))] {
        let p = write(&d.path().join(name), &data);
        let out = tmp();
        let l = list_path(&p, 0).unwrap();
        assert_eq!(l.entries.len(), 1, "{name}");
        let got = unpack_path(&p, out.path(), &[Want { name: l.entries[0].name.clone(), out: "rom".into() }], 1 << 20).unwrap();
        assert_eq!(got[0].size, rom.len() as u64, "{name}");
        assert_eq!(fs::read(out.path().join("rom")).unwrap(), rom, "{name}");
    }
}

#[test]
fn links_are_never_listed() {
    let d = tmp();
    let zp = write(
        &d.path().join("a.zip"),
        &zip_bytes(&[zf("Game.sfc", b"rom"), ZipFile { name: "evil.sfc", data: b"/etc/passwd", symlink: true }]),
    );
    let tp = write(
        &d.path().join("a.tar"),
        &tar_bytes(&[
            tf("Game.sfc", b"rom"),
            TarFile { name: "evil.sfc", data: b"", kind: tar::EntryType::Symlink, link: "/etc/passwd" },
            TarFile { name: "hard.sfc", data: b"", kind: tar::EntryType::Link, link: "../../x" },
        ]),
    );
    for p in [fixture("link.7z"), fixture("link.rar"), zp, tp] {
        assert_eq!(names(&p), "Game.sfc", "{}", p.display());
    }
}

#[test]
fn password_protected_archives_are_said_to_be() {
    for n in ["locked-names.7z", "locked-names.rar", "locked-content.rar", "locked.zip"] {
        assert_eq!(list_path(&fixture(n), 0).unwrap_err(), Error::Encrypted, "{n}");
    }
    // A 7z can keep its names readable and lock only its contents. That can't be seen from
    // its headers, and reading a byte of it means decoding a whole block, so it's listed like
    // any other and says so when unpacked.
    list_path(&fixture("locked-content.7z"), 0).unwrap();
    let out = tmp();
    let l = list_path(&fixture("locked-content.7z"), 0).unwrap();
    let want = Want { name: l.entries[0].name.clone(), out: "x.bin".into() };
    assert_eq!(unpack_path(&fixture("locked-content.7z"), out.path(), &[want], 1 << 20).unwrap_err(), Error::Encrypted);
}

#[test]
fn names_that_climb_out_are_refused() {
    let d = tmp();
    let evil = [
        "../evil.sfc",
        "..\\evil.sfc",
        "a/../../evil.sfc",
        "/etc/evil.sfc",
        "C:\\evil.sfc",
        "C:/evil.sfc",
        "a\x00b.sfc",
        "\\\\server\\share\\evil.sfc",
    ];
    for (i, name) in evil.iter().enumerate() {
        let zp = write(&d.path().join(format!("z{i}.zip")), &zip_bytes(&[zf("good.sfc", b"x"), zf(name, b"x")]));
        assert_eq!(list_path(&zp, 0).unwrap_err(), Error::Unsafe, "zip {name:?}");
        if name.contains('\0') {
            continue; // a tar can't even hold one
        }
        let tp = write(&d.path().join(format!("t{i}.tar")), &tar_bytes(&[tf(name, b"x")]));
        assert_eq!(list_path(&tp, 0).unwrap_err(), Error::Unsafe, "tar {name:?}");
    }
    for ok in ["a/b.sfc", "./a.sfc", "a//b.sfc", "Game (USA) [!].sfc", "ゲーム.sfc"] {
        clean_name(ok).unwrap_or_else(|e| panic!("{ok:?} should be fine: {e:?}"));
    }
}

/// Even a name the checks miss can't leave the folder.
#[test]
fn writing_cant_leave_the_folder() {
    let d = tmp();
    let dst = d.path().join("dst");
    fs::create_dir(&dst).unwrap();
    let zp = write(&d.path().join("a.zip"), &zip_bytes(&[zf("game.sfc", b"rom")]));
    for out in ["../outside.sfc", "/abs.sfc", "a/../../outside.sfc", ""] {
        let r = unpack_path(&zp, &dst, &[Want { name: "game.sfc".into(), out: out.into() }], 1 << 20);
        assert!(r.is_err(), "{out:?} was written");
    }
    assert!(!d.path().join("outside.sfc").exists());
}

#[test]
fn too_many_entries() {
    let d = tmp();
    let mut w = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
    for i in 0..=MAX_ENTRIES {
        w.start_file(format!("{i}.sfc"), zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Stored))
            .unwrap();
    }
    let zp = write(&d.path().join("a.zip"), &w.finish().unwrap().into_inner());
    assert_eq!(list_path(&zp, 0).unwrap_err(), Error::TooMany);
    let files: Vec<String> = (0..=MAX_ENTRIES).map(|i| format!("{i}.sfc")).collect();
    let refs: Vec<TarFile> = files.iter().map(|n| tf(n, b"")).collect();
    let tp = write(&d.path().join("a.tar"), &tar_bytes(&refs));
    assert_eq!(list_path(&tp, 0).unwrap_err(), Error::TooMany);
}

#[test]
fn absurd_sizes() {
    let d = tmp();
    // A tar header promising more than anything could hold, with nothing behind it.
    let mut h = tar::Header::new_gnu();
    h.set_path("big.sfc").unwrap();
    h.set_size(MAX_UNPACKED + 1);
    h.set_mode(0o644);
    h.set_cksum();
    let p = write(&d.path().join("big.tar"), h.as_bytes());
    assert_eq!(list_path(&p, 0).unwrap_err(), Error::TooBig);
}

/// What comes out may be far more than the headers said.
#[test]
fn lying_archives_stop_at_the_limit() {
    let d = tmp();
    let zeros = vec![0u8; 8 << 20];
    let gp = write(&d.path().join("a.sfc.gz"), &gz_bytes(&zeros, ""));
    let dst = tmp();
    let want = [Want { name: "a.sfc".into(), out: "game.sfc".into() }];
    assert_eq!(unpack_path(&gp, dst.path(), &want, 1 << 20).unwrap_err(), Error::TooBig);
    assert!(!dst.path().join("game.sfc").exists(), "a file that went over the limit was kept");

    // A zip whose headers say 100 bytes for a file of 8 MB.
    let mut z = zip_bytes(&[zf("lie.sfc", &zeros)]);
    let cd = z.windows(4).position(|w| w == b"PK\x01\x02").unwrap();
    z[cd + 24..cd + 28].copy_from_slice(&100u32.to_le_bytes());
    let lh = z.windows(4).position(|w| w == b"PK\x03\x04").unwrap();
    z[lh + 22..lh + 26].copy_from_slice(&100u32.to_le_bytes());
    let zp = write(&d.path().join("lie.zip"), &z);
    let want = [Want { name: "lie.sfc".into(), out: "game.sfc".into() }];
    // Which of the checks catches it first doesn't matter.
    let e = unpack_path(&zp, tmp().path(), &want, 1 << 30).unwrap_err();
    assert!(e == Error::TooBig || e == Error::Damaged, "{e:?}");
}

#[test]
fn scan_budget_stops_at_a_glance() {
    let d = tmp();
    let first = [1u8, 2, 3, 4].repeat(1 << 18);
    let p = write(&d.path().join("a.tar.gz"), &gz_bytes(&tar_bytes(&[tf("a.iso", &first), tf("b.cue", b"x")]), ""));
    let got = list_path(&p, 1024).unwrap();
    assert!(got.partial);
    assert_eq!(join(&entry_names(&got)), "a.iso");
    let got = list_path(&p, 0).unwrap();
    assert!(!got.partial);
    assert_eq!(join(&entry_names(&got)), "a.iso | b.cue");
}

#[test]
fn base_name() {
    use witty_comic::{base_name, is_later_volume};
    for (input, want) in [
        ("Game (USA).7z", "Game (USA)"),
        ("Game (USA) [!].zip", "Game (USA) [!]"),
        ("Game (USA).tar.gz", "Game (USA)"),
        ("Game.TGZ", "Game"),
        ("Game.part1.rar", "Game"),
        ("Game.part01.rar", "Game"),
        ("Game.sfc.gz", "Game.sfc"),
        ("Dr. Who.7z", "Dr. Who"),
        ("Game (USA).7z.001", "Game (USA)"),
        ("Game.tar.xz", "Game"),
        ("Game.tbz2", "Game"),
        ("Game.sfc.zst", "Game.sfc"),
        ("Game.tar.ZST", "Game"),
    ] {
        assert_eq!(base_name(input), want, "{input}");
    }
    assert!(is_later_volume("Game.part2.rar") && is_later_volume("Game.part10.RAR"));
    assert!(!is_later_volume("Game.part1.rar") && !is_later_volume("Game.part01.rar") && !is_later_volume("Game.rar"));
}

// ------------------------------------------------------------------------- the fuzz tests

/// Fuzzing, as loops over seeds and what a small generator makes of them: a name is only
/// ever a plain relative path, and no bytes make a lister crash.
struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }
}

#[test]
fn fuzz_clean_name() {
    let mut seeds: Vec<String> =
        ["game.bin", "../x", "..\\x", "/abs", "C:x", "a/../../b", "CON", "a\x00b", "x:stream", ""].iter().map(|s| s.to_string()).collect();
    let mut rng = Rng(0x9e37_79b9_7f4a_7c15);
    let alphabet: Vec<char> = "ab./\\: \x00\x01~CON?*\u{3042}".chars().collect();
    for _ in 0..5000 {
        let n = (rng.next() % 12) as usize;
        seeds.push((0..n).map(|_| alphabet[(rng.next() % alphabet.len() as u64) as usize]).collect());
    }
    for s in &seeds {
        if let Ok(out) = clean_name(s) {
            assert!(!out.is_empty() && !out.starts_with('/') && !out.contains('\\'), "{s:?} -> {out:?}");
            assert!(out.split('/').all(|seg| !seg.is_empty() && seg != "." && seg != ".."), "{s:?} -> {out:?}");
            assert!(!out.chars().any(|c| (c as u32) < 0x20), "{s:?} -> {out:?}");
        }
    }
}

#[test]
fn fuzz_list_file() {
    let seeds: Vec<Vec<u8>> = vec![
        b"PK\x03\x04".to_vec(),
        b"PK\x05\x06\x00\x00\x00\x00\xff\xff\xff\xff\xff\xff\xff\xff\xff\xff\xff\xff\xff\xff\xff\xff\x00\x00".to_vec(),
        b"Rar!\x1a\x07\x00".to_vec(),
        b"7z\xbc\xaf\x27\x1c".to_vec(),
    ];
    let d = tmp();
    let mut rng = Rng(0x1234_5678_9abc_def1);
    let mut inputs = seeds.clone();
    for _ in 0..300 {
        let mut b = seeds[(rng.next() % seeds.len() as u64) as usize].clone();
        for _ in 0..(rng.next() % 40) {
            b.push(rng.next() as u8);
        }
        if !b.is_empty() && rng.next().is_multiple_of(3) {
            let at = (rng.next() % b.len() as u64) as usize;
            b[at] = rng.next() as u8;
        }
        inputs.push(b);
    }
    for b in &inputs {
        for name in ["a.zip", "a.7z", "a.rar"] {
            let p = write(&d.path().join(name), b);
            let _ = list_path(&p, 1 << 20);
        }
    }
}

/// The parts of a split 7-Zip archive are one archive: listed and unpacked through the first, with
/// a clear answer when one isn't there. The fixtures are real 7-Zip volumes.
#[test]
fn split_7z_volumes_read_as_one_archive() {
    let l = list_path(&fixture("split7.7z.001"), 0).unwrap();
    assert_eq!(l.entries.len(), 1);
    let out = tmp();
    let want = Want { name: l.entries[0].name.clone(), out: "game".into() };
    let got = unpack_path(&fixture("split7.7z.001"), out.path(), &[want], 16 << 20).unwrap();
    assert_eq!(Some(got[0].size), l.entries[0].size);

    assert_eq!(entry_names(&list_path(&fixture("book.cb7.001"), 0).unwrap()), ["page1.png", "page2.png", "page3.png"]);
    let parts = ["book.cb7.001", "book.cb7.002", "book.cb7.003"];
    // Without the last part, without one in the middle, and from a later part.
    for (keep, open) in [(vec![0, 1], 0), (vec![0, 2], 0), (vec![0], 0), (vec![1, 2], 1)] {
        let d = tmp();
        for i in keep {
            std::fs::copy(fixture(parts[i]), d.path().join(parts[i])).unwrap();
        }
        let first = d.path().join(parts[open]);
        let got = list_path(&first, 0);
        if open == 0 {
            assert_eq!(got.unwrap_err(), Error::MissingPart);
        } else {
            assert!(got.is_err(), "a later part is no archive by itself");
        }
    }
    // More parts than are ever taken.
    let d = tmp();
    for n in 1..=witty_comic::MAX_VOLUMES + 1 {
        std::fs::copy(fixture("book.cb7.001"), d.path().join(format!("many.cb7.{n:03}"))).unwrap();
    }
    assert_eq!(list_path(&d.path().join("many.cb7.001"), 0).unwrap_err(), Error::TooMany);
    assert_eq!(Error::from_code(Error::MissingPart.code()), Error::MissingPart);
    assert!(witty_comic::is_later_volume("Book.cb7.002") && witty_comic::is_later_volume("Book.7z.010"));
    assert!(!witty_comic::is_later_volume("Book.cb7.001") && !witty_comic::is_later_volume("Book.cbz.002"));
    assert_eq!(witty_comic::base_name("Book.cb7.001"), "Book");
}
