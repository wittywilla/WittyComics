// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
#![allow(missing_docs)]

//! Port of library/comics_limits_test.go: DjVu is drawn by a program of its own, a few pages at a
//! time. The programs here are scripts that stand in for DjVuLibre, so they need a shell; the
//! tests that need the real tools skip with a message when `ddjvu` isn't on `PATH`.

mod common;

use common::*;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};
use witty_comic::djvu::{Djvu, DjvuTools, LOOK_AGAIN, ToolLookup, pages_from_header, pnm_to_jpeg, search_in};
use witty_comic::{Cancel, DRAWS_AT_ONCE, Error};

#[cfg(unix)]
fn script(dir: &Path, name: &str, body: &str) -> PathBuf {
    use std::os::unix::fs::PermissionsExt;
    let p = dir.join(name);
    std::fs::write(&p, format!("#!/bin/sh\n{body}")).unwrap();
    std::fs::set_permissions(&p, std::fs::Permissions::from_mode(0o755)).unwrap();
    p
}

fn book(dir: &Path) -> PathBuf {
    write(&dir.join("book.djvu"), b"AT&TFORM")
}

/// Each page of a DjVu book starts a program, for anyone who can open the book, so turning pages
/// quickly (or asking for all of them at once) can't mean as many programs as there are pages.
#[cfg(unix)]
#[test]
fn djvu_draws_a_few_at_a_time() {
    let d = tmp();
    let (bin, state) = (tmp(), tmp());
    let s = state.path().display();
    let ddjvu = script(
        bin.path(),
        "ddjvu",
        &format!(
            "mkdir -p '{s}/active'\ntouch \"{s}/active/$$\"\nls '{s}/active' | wc -l >> '{s}/counts'\nsleep 0.3\nrm -f \"{s}/active/$$\"\nexit 1\n"
        ),
    );
    let djvu = Djvu::new(DjvuTools { ddjvu: Some(ddjvu), djvused: None });
    let b = book(d.path());
    let cache = d.path().join("cache");
    std::thread::scope(|sc| {
        for page in 0..12 {
            let (djvu, b, cache) = (&djvu, &b, &cache);
            sc.spawn(move || {
                let _ = djvu.page_file(cache, "k", b, page, &Cancel::new());
            });
        }
    });
    let counts = std::fs::read_to_string(state.path().join("counts")).unwrap();
    let most = counts.split_whitespace().filter_map(|l| l.parse::<usize>().ok()).max().unwrap();
    assert!(most <= DRAWS_AT_ONCE, "{most} programs at once");
    assert_eq!(counts.split_whitespace().count(), 12, "every page was tried");
}

/// Listing a DjVu book's pages asks a program too, and the reader asks on every page turned.
#[cfg(unix)]
#[test]
fn djvu_page_count_is_asked_once() {
    let d = tmp();
    let bin = tmp();
    let calls = d.path().join("calls");
    let djvused = script(bin.path(), "djvused", &format!("echo x >> '{}'\necho 7\n", calls.display()));
    let djvu = Djvu::new(DjvuTools { ddjvu: None, djvused: Some(djvused) });
    let b = book(d.path());
    for _ in 0..5 {
        assert_eq!(djvu.page_names(&b, &Cancel::new()).len(), 7);
    }
    assert_eq!(djvu.page_names(&b, &Cancel::new())[0], "1.jpg");
    assert_eq!(std::fs::read_to_string(calls).unwrap().matches('x').count(), 1);
}

/// The formats page asks whether DjVuLibre is there on every visit, and looking through PATH
/// costs a stat for each folder and, on Windows, each extension.
#[test]
fn djvu_tool_is_looked_for_once() {
    let empty = tmp();
    let dirs = std::env::join_paths([empty.path()]).unwrap();
    let looked = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let l2 = looked.clone();
    let lookup = ToolLookup::with_search(move |n| {
        l2.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        search_in(n, Some(&dirs))
    });
    assert!(!lookup.has_djvu(), "found in an empty PATH");
    let kept = std::env::current_dir().unwrap().join("kept");
    lookup.remember("ddjvu", Some(kept.clone()), Instant::now());
    assert_eq!(lookup.find("ddjvu"), Some(kept.clone()), "looked again");
    lookup.remember("ddjvu", Some(kept), Instant::now() - LOOK_AGAIN - Duration::from_secs(1));
    assert_eq!(lookup.find("ddjvu"), None, "an answer older than a minute was kept");
    assert_eq!(looked.load(std::sync::atomic::Ordering::SeqCst), 2);
}

#[test]
fn pages_are_counted_from_the_directory_without_a_program() {
    let d = tmp();
    let mut dirm = b"AT&TFORM\0\0\0\0DJVMDIRM".to_vec();
    dirm.extend_from_slice(&[0, 0, 0, 0, 0]);
    dirm[25] = 0x01;
    dirm[26] = 0x2c;
    dirm.resize(48, 0);
    assert_eq!(pages_from_header(&write(&d.path().join("m.djvu"), &dirm)), 300);
    assert_eq!(pages_from_header(&write(&d.path().join("s.djvu"), b"AT&TFORM\0\0\0\0DJVUINFO")), 1);
    assert_eq!(pages_from_header(&write(&d.path().join("x.djvu"), b"nothing here at all")), 0);
    let djvu = Djvu::new(DjvuTools::default());
    assert_eq!(djvu.pages(&d.path().join("m.djvu"), &Cancel::new()), 300);
    assert!(!djvu.can_draw());
    assert_eq!(djvu.page_file(d.path(), "k", &d.path().join("m.djvu"), 0, &Cancel::new()).unwrap_err(), Error::NeedsDjVu);
}

#[test]
fn drawn_pictures_become_jpeg() {
    let ppm: Vec<u8> = b"P6\n# a comment\n2 2\n255\n".iter().copied().chain([255, 0, 0, 0, 255, 0, 0, 0, 255, 9, 9, 9]).collect();
    let pgm: Vec<u8> = b"P5\n3 1\n255\n".iter().copied().chain([0, 128, 255]).collect();
    let pbm: Vec<u8> = b"P4\n10 2\n".iter().copied().chain([0b1010_1010, 0b1100_0000, 0, 0]).collect();
    for pnm in [&ppm, &pgm, &pbm] {
        let j = pnm_to_jpeg(pnm).unwrap();
        assert_eq!(&j[..3], &[0xff, 0xd8, 0xff]);
    }
    assert_eq!(pnm_to_jpeg(b"P6\n2 2\n255\nshort").unwrap_err(), Error::Damaged);
    assert_eq!(pnm_to_jpeg(b"GIF").unwrap_err(), Error::Damaged);
    assert_eq!(pnm_to_jpeg(b"P6\n0 0\n255\n").unwrap_err(), Error::Damaged);
}

#[cfg(unix)]
#[test]
fn a_page_drawn_by_the_tool_is_cached_as_a_jpeg() {
    let d = tmp();
    let bin = tmp();
    let ddjvu = script(bin.path(), "ddjvu", "for a; do last=$a; done\nprintf 'P5\\n2 1\\n255\\n\\000\\377' > \"$last\"\n");
    let djvu = Djvu::new(DjvuTools { ddjvu: Some(ddjvu), djvused: None });
    let b = book(d.path());
    let cache = d.path().join("cache");
    let p = djvu.page_file(&cache, "k", &b, 3, &Cancel::new()).unwrap();
    assert!(p.ends_with("00003.jpg"));
    let bytes = std::fs::read(&p).unwrap();
    assert_eq!(witty_comic::sniff_picture(&bytes).unwrap().content_type(), "image/jpeg");
    assert_eq!(std::fs::read_dir(p.parent().unwrap()).unwrap().count(), 1, "nothing else was left");
    assert_eq!(djvu.page_file(&cache, "k", &b, 3, &Cancel::new()).unwrap(), p);
}

#[cfg(unix)]
#[test]
fn a_page_that_takes_too_long_is_stopped() {
    let d = tmp();
    let bin = tmp();
    let ddjvu = script(bin.path(), "ddjvu", "sleep 30\n");
    let djvu = Djvu::new(DjvuTools { ddjvu: Some(ddjvu), djvused: None });
    let cancel = Cancel::new();
    let c2 = cancel.clone();
    let t = std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(300));
        c2.cancel();
    });
    let start = Instant::now();
    let e = djvu.page_file(&d.path().join("c"), "k", &book(d.path()), 0, &cancel).unwrap_err();
    t.join().unwrap();
    assert_eq!(e, Error::Cancelled);
    assert!(start.elapsed() < Duration::from_secs(10));
}

/// With the real tools: a one-page book made with `cjb2`, drawn with `ddjvu`.
#[test]
fn real_ddjvu_draws_a_page() {
    let lookup = ToolLookup::new();
    let (Some(ddjvu), Some(cjb2)) = (lookup.find("ddjvu"), lookup.find("cjb2")) else {
        eprintln!("skipped: ddjvu and cjb2 (DjVuLibre) aren't on PATH");
        return;
    };
    let d = tmp();
    let mut pbm = b"P4\n64 64\n".to_vec();
    pbm.extend((0..64 * 8).map(|i| if (i / 8) % 2 == 0 { 0xF0 } else { 0x0F }));
    let src = write(&d.path().join("in.pbm"), &pbm);
    let out = d.path().join("one.djvu");
    let ok = std::process::Command::new(cjb2).arg(&src).arg(&out).status().unwrap().success();
    assert!(ok, "cjb2 failed");
    let djvu = Djvu::new(DjvuTools { ddjvu: Some(ddjvu), djvused: lookup.find("djvused") });
    assert_eq!(djvu.pages(&out, &Cancel::new()), 1);
    let p = djvu.page_file(&d.path().join("cache"), "real", &out, 0, &Cancel::new()).unwrap();
    assert_eq!(&std::fs::read(p).unwrap()[..3], &[0xff, 0xd8, 0xff]);
}
