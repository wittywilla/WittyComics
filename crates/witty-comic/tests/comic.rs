// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
#![allow(missing_docs)]

//! The comic parts of the Go books tests, and tests of what is new here: ZIP read in place,
//! pages unpacked into a cache, page answers.

mod common;

use common::*;
use std::io;
use std::sync::atomic::{AtomicU64, Ordering};
use witty_comic::*;

#[test]
fn natural_order() {
    let mut p = vec!["p10.jpg", "p2.jpg", "p1.jpg", "P3.jpg"];
    p.sort_by(|a, b| {
        if natural_less(a, b) {
            std::cmp::Ordering::Less
        } else if natural_less(b, a) {
            std::cmp::Ordering::Greater
        } else {
            std::cmp::Ordering::Equal
        }
    });
    assert_eq!(p, ["p1.jpg", "p2.jpg", "P3.jpg", "p10.jpg"]);
}

#[test]
fn page_names_skip_what_is_left_behind() {
    let got = page_names([
        "b/10.jpg",
        "b/2.JPG",
        "__MACOSX/b/1.jpg",
        "b/.hidden.jpg",
        "b/.thumbs/3.png",
        "ComicInfo.xml",
        "b/readme.txt",
        "a.webp",
        "b/9.heic",
    ]);
    assert_eq!(got, ["a.webp", "b/2.JPG", "b/9.heic", "b/10.jpg"]);
    assert!(is_web_page("a.WEBP") && !is_web_page("b/9.heic"));
}

/// A comic of thousands of pages is an ordinary file.
#[test]
fn a_large_comic_still_opens() {
    let names: Vec<String> = (0..5000).map(|i| format!("Volume 1/Chapter 2/page{i}.jpg")).collect();
    let files: Vec<ZipFile> = names.iter().map(|n| zf(n, b"")).collect();
    let comic = ZipComic::open(zip_bytes(&files)).unwrap();
    assert_eq!(comic.pages().len(), 5000);
    assert_eq!(comic.pages()[1], "Volume 1/Chapter 2/page1.jpg");
    assert_eq!(comic.pages()[4999], "Volume 1/Chapter 2/page4999.jpg");
}

#[test]
fn zip_pages_come_in_reading_order_with_their_content_type() {
    let zip = zip_bytes(&[zf("p10.png", &png(10)), zf("p2.jpg", &jpeg(2)), zf("notes.txt", b"hi"), zf("p1.jpg", &jpeg(1))]);
    let mut c = ZipComic::open(zip).unwrap();
    assert_eq!(c.pages(), ["p1.jpg", "p2.jpg", "p10.png"]);
    let p = c.read_page(2).unwrap();
    assert_eq!((p.content_type, p.bytes), ("image/png", png(10)));
    assert_eq!(c.read_page(0).unwrap().content_type, "image/jpeg");
    assert_eq!(c.read_page(3).unwrap_err(), Error::NoSuchPage);
}

#[test]
fn a_page_is_what_its_bytes_say_not_its_name() {
    let zip = zip_bytes(&[zf("000.jpg", &png(0)), zf("001.jpg", b"not a picture"), zf("002.tif", &jpeg(2))]);
    let mut c = ZipComic::open(zip).unwrap();
    assert_eq!(c.read_page(0).unwrap().content_type, "image/png");
    assert_eq!(c.read_page(1).unwrap_err(), Error::Picture);
    // Listed like any picture, and shown by what it is.
    assert_eq!(c.read_page(2).unwrap().content_type, "image/jpeg");
}

#[test]
fn a_page_above_the_answer_limit_is_refused_with_a_code() {
    let mut big = jpeg(0);
    big.extend(std::iter::repeat_n(7u8, MAX_PAGE_ANSWER as usize));
    let mut c = ZipComic::open(zip_bytes(&[zf("a.jpg", &big), zf("b.jpg", &jpeg(1))])).unwrap();
    let e = c.read_page(0).unwrap_err();
    assert_eq!((e, e.code()), (Error::PageTooBig, "pagetoobig"));
    c.read_page(1).unwrap();
    // And on disk.
    let d = tmp();
    let p = write(&d.path().join("00000.jpg"), &big);
    assert_eq!(unpacked_page_bytes(&p).unwrap_err(), Error::PageTooBig);
}

#[test]
fn picture_kinds() {
    let avif = [0, 0, 0, 0x1c, b'f', b't', b'y', b'p', b'a', b'v', b'i', b'f', 0, 0, 0, 0, b'm', b'i', b'f', b'1'];
    let webp = *b"RIFF\x10\0\0\0WEBPVP8 ";
    for (b, want) in [
        (&jpeg(0)[..], Some("image/jpeg")),
        (&png(0)[..], Some("image/png")),
        (&b"GIF89a.."[..], Some("image/gif")),
        (&webp[..], Some("image/webp")),
        (&avif[..], Some("image/avif")),
        (&b"BM\0\0\0\0\0\0\0\0\0\0\0\0\0\0"[..], Some("image/bmp")),
        (&b"II*\0"[..], None),
        (&b""[..], None),
    ] {
        assert_eq!(sniff_picture(b).map(|p| p.content_type()), want);
    }
}

/// Counts what is asked of a source, and gives at most `cap` bytes a time, as a ranged read of
/// the host does.
struct Counting {
    data: Vec<u8>,
    cap: usize,
    calls: AtomicU64,
    bytes: AtomicU64,
}

impl RandomAccess for Counting {
    fn len(&self) -> io::Result<u64> {
        Ok(self.data.len() as u64)
    }
    fn read_at(&self, offset: u64, buf: &mut [u8]) -> io::Result<usize> {
        self.calls.fetch_add(1, Ordering::SeqCst);
        let take = buf.len().min(self.cap);
        let n = self.data.as_slice().read_at(offset, &mut buf[..take])?;
        self.bytes.fetch_add(n as u64, Ordering::SeqCst);
        Ok(n)
    }
}

#[test]
fn a_zip_is_read_in_place_with_few_reads() {
    // 300 pages of 40 KB that don't compress: 12 MB, of which a page is all that's needed.
    let mut state = 1u64;
    let pages: Vec<Vec<u8>> = (0..300)
        .map(|i| {
            let mut v = jpeg(i as u8);
            v.extend((0..40_000).map(|_| {
                state = state.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
                (state >> 56) as u8
            }));
            v
        })
        .collect();
    let names: Vec<String> = (0..300).map(|i| format!("page{i:03}.jpg")).collect();
    let files: Vec<ZipFile> = names.iter().zip(&pages).map(|(n, d)| zf(n, d)).collect();
    let data = zip_bytes(&files);
    let total = data.len() as u64;
    let src = Counting { data, cap: 4 << 20, calls: AtomicU64::new(0), bytes: AtomicU64::new(0) };
    let mut c = ZipComic::open(&src).unwrap();
    let opened = src.calls.load(Ordering::SeqCst);
    let page = c.read_page(250).unwrap();
    assert_eq!(page.bytes, pages[250]);
    let calls = src.calls.load(Ordering::SeqCst);
    assert!(opened <= 4, "{opened} reads to open");
    assert!(calls - opened <= 3, "{} reads for a page", calls - opened);
    assert!(src.bytes.load(Ordering::SeqCst) < total / 2, "read {} of {total}", src.bytes.load(Ordering::SeqCst));
}

#[test]
fn short_reads_are_coped_with() {
    let zip = zip_bytes(&[zf("a.png", &png(1)), zf("b.png", &png(2))]);
    let src = Counting { data: zip, cap: 7, calls: AtomicU64::new(0), bytes: AtomicU64::new(0) };
    let mut c = ZipComic::open(&src).unwrap();
    assert_eq!(c.read_page(1).unwrap().bytes, png(2));
    assert_eq!(sniff_source(&src, "x.cbr").unwrap(), Kind::Zip);
}

#[test]
fn archives_are_known_by_their_bytes() {
    let tar = tar_bytes(&[tf("a.png", &png(1))]);
    for (bytes, name, want) in [
        (zip_bytes(&[zf("a.png", &png(1))]), "x.cbr", Kind::Zip),
        (b"Rar!\x1a\x07\x00rest".to_vec(), "x.cbz", Kind::Rar),
        (b"7z\xbc\xaf\x27\x1c\0\x04".to_vec(), "x.cbr", Kind::SevenZ),
        (tar.clone(), "x.cbt", Kind::Tar),
        (tar, "x.bin", Kind::Tar),
        (gz_bytes(b"x", ""), "x.tar.gz", Kind::TarCompressed(Compression::Gz)),
        (gz_bytes(b"x", ""), "x.jpg.gz", Kind::Single(Compression::Gz)),
        (b"AT&TFORM\0\0\0\0DJVMDIRM".to_vec(), "x.djvu", Kind::Djvu),
        (b"hello".to_vec(), "x.cbz", Kind::Unknown),
    ] {
        assert_eq!(sniff(&bytes, name), want, "{name}");
    }
}

fn comic_tar(n: usize) -> Vec<u8> {
    let names: Vec<String> = (1..=n).map(|i| format!("pages/p{i}.png")).collect();
    let datas: Vec<Vec<u8>> = (1..=n).map(|i| png(i as u8)).collect();
    let mut files: Vec<TarFile> = names.iter().zip(&datas).map(|(n, d)| tf(n, d)).collect();
    files.push(tf("ComicInfo.xml", b"<ComicInfo/>"));
    tar_bytes(&files)
}

#[test]
fn unpacked_comics_come_out_a_few_pages_at_a_time() {
    let d = tmp();
    let archive = write(&d.path().join("book.cbt"), &comic_tar(30));
    let cache = d.path().join("cache");
    let cancel = Cancel::new();
    let c = UnpackedComic::open(&archive, "book-1", &cache, Runner::InProcess, &cancel).unwrap();
    assert_eq!(c.pages().len(), 30);
    assert_eq!(c.pages()[9], "pages/p10.png");
    let p = c.page(9, &cancel).unwrap();
    assert_eq!((p.content_type, p.bytes), ("image/png", png(10)));
    // Page 10 and the 11 after it came out together; the rest didn't.
    let dir = comic_dir(&cache, "book-1");
    let have = std::fs::read_dir(&dir).unwrap().count();
    assert_eq!(have, READ_AHEAD);
    assert!(dir.join("00009.png").exists() && dir.join("00020.png").exists() && !dir.join("00021.png").exists());
    // A page already there needs no archive.
    std::fs::remove_file(&archive).unwrap();
    assert_eq!(c.page(15, &cancel).unwrap().bytes, png(16));
    assert_eq!(c.page_file(30, &cancel).unwrap_err(), Error::NoSuchPage);
}

#[test]
fn unpacked_rar_and_7z_pages_unpack() {
    // The fixtures hold made-up files with no pictures, so ask for their bytes by name.
    for (fixture_name, names) in [
        ("cart.rar", &["Game (USA).sfc", "readme.txt"][..]),
        ("cart-solid.rar", &["readme.txt"][..]),
        ("cart.7z", &["readme.txt", "Game (USA).sfc"][..]),
        ("disc-solid.7z", &["Game.cue", "Game (Track 2).bin"][..]),
        ("disc-notsolid.7z", &["Game (Track 2).bin"][..]),
        ("disc-solid.rar", &["Game (Track 2).bin"][..]),
        ("cart.tar.bz2", &["Game.sfc"][..]),
        ("split.part1.rar", &["Game.sfc"][..]),
    ] {
        let out = tmp();
        let want: Vec<Want> = names.iter().enumerate().map(|(i, n)| Want { name: n.to_string(), out: format!("{i:05}.bin") }).collect();
        let got = unpack_path(&fixture(fixture_name), out.path(), &want, 1 << 30).unwrap_or_else(|e| panic!("{fixture_name}: {e:?}"));
        assert_eq!(got.len(), want.len(), "{fixture_name}");
        for w in &want {
            let g = got.iter().find(|g| g.out == w.out).unwrap_or_else(|| panic!("{fixture_name} {} not written", w.name));
            assert!(g.size > 0 && std::fs::metadata(out.path().join(&w.out)).unwrap().len() == g.size, "{fixture_name} {}", w.name);
        }
        // Unpacked twice, the same.
        let first = std::fs::read(out.path().join(&want[0].out)).unwrap();
        let again = tmp();
        unpack_path(&fixture(fixture_name), again.path(), &want, 1 << 30).unwrap();
        assert_eq!(std::fs::read(again.path().join(&want[0].out)).unwrap(), first, "{fixture_name}");
    }
    // A file the archive doesn't hold is damage, and nothing is left behind.
    let out = tmp();
    let e = unpack_path(&fixture("cart.7z"), out.path(), &[Want { name: "nothing.bin".into(), out: "x.bin".into() }], 1 << 20).unwrap_err();
    assert_eq!(e, Error::Damaged);
}

#[test]
fn spooling_copies_a_source_whole() {
    let d = tmp();
    let data: Vec<u8> = (0..100_000u32).map(|i| (i % 251) as u8).collect();
    let src = Counting { data: data.clone(), cap: 30_000, calls: AtomicU64::new(0), bytes: AtomicU64::new(0) };
    let p = d.path().join("spooled.cbr");
    spool(&src, &p, 1 << 20).unwrap();
    assert_eq!(std::fs::read(&p).unwrap(), data);
    assert_eq!(spool(&src, &d.path().join("x"), 10).unwrap_err(), Error::TooBig);
    assert!(!d.path().join("x").exists());
}

#[cfg(unix)] // a folder's time can only be set through an open handle on Unix
#[test]
fn trimmed_cache_drops_the_oldest_first() {
    let d = tmp();
    let root = d.path();
    for (i, name) in ["old", "mid", "new"].iter().enumerate() {
        let dir = root.join(name);
        std::fs::create_dir(&dir).unwrap();
        write(&dir.join("f"), &[0u8; 1000]);
        let t = std::time::SystemTime::now() - std::time::Duration::from_secs(1000 - i as u64 * 100);
        std::fs::File::open(&dir).unwrap().set_modified(t).unwrap();
    }
    trim_cache(root, "", 2500);
    assert!(!root.join("old").exists() && root.join("mid").exists() && root.join("new").exists());
    trim_cache(root, "ne", 0);
    assert!(root.join("mid").exists() && !root.join("new").exists());
}

#[test]
fn a_named_entry_beside_the_pages_is_read_up_to_a_limit() {
    let zip = zip_bytes(&[zf("a/p1.png", &png(1)), zf("a/comicinfo.XML", b"<ComicInfo/>"), zf("b/big.xml", &[b'x'; 100])]);
    let mut c = ZipComic::open(zip).unwrap();
    let low = |n: &str| n.to_lowercase().ends_with("comicinfo.xml");
    assert_eq!(c.read_named(low, 1 << 20).unwrap().as_deref(), Some(&b"<ComicInfo/>"[..]));
    assert_eq!(c.read_named(|n| n == "nothing", 1 << 20).unwrap(), None);
    assert_eq!(c.read_named(|n| n.ends_with("big.xml"), 50), Err(Error::TooBig));
}
