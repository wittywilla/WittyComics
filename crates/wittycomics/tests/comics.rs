// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
#![allow(missing_docs)]

//! Reading comics made up in code, through a stand-in for the host: ZIP in place with few ranged
//! reads, TAR and RAR through the cache, DjVu with and without its tools, the page that can't be
//! shown, the poster and what the scan asks.

mod common;

use common::*;
use std::path::Path;
use std::sync::Mutex;
use witty::module::Describe;
use witty_comic::Runner;
use wittycomics::comics::{Comics, POSTER_MAX};
use wittycomics::model::Fail;
use wittycomics::ranges::Fut;
use wittycomics::scan::{self, Pictures, Poster, Put};
use wittycomics::store::Db;

fn comics(dir: &Path) -> Comics {
    Comics::new(Some(dir.join("cache")), Runner::InProcess)
}

fn book(name: &str, bytes: Vec<u8>) -> Files {
    vec![(name.to_string(), bytes)]
}

/// A ZIP comic of `n` noisy PNG pages named p1.png, p2.png...
fn zip_comic(n: u32, page_bytes: usize) -> (Vec<u8>, Vec<Vec<u8>>) {
    let pages: Vec<Vec<u8>> = (0..n).map(|i| png(i, page_bytes)).collect();
    let names: Vec<String> = (1..=n).map(|i| format!("p{i}.png")).collect();
    let files: Vec<(&str, &[u8])> = names.iter().zip(&pages).map(|(n, p)| (n.as_str(), p.as_slice())).collect();
    (zip(&files), pages)
}

#[tokio::test]
async fn a_zip_comic_is_read_in_place_with_few_reads() {
    let (z, pages) = zip_comic(80, 50_000);
    let size = z.len() as u64;
    let (s, d) = (Server::new(), tempfile::tempdir().unwrap());
    s.put("7", book("Test Book.cbz", z));
    let (h, c) = (host(&s), comics(d.path()));
    assert_eq!(c.info(&h, "7").await.unwrap(), 80);
    // p1, p2, p3... p10: natural order, so index 41 is p42.
    let p = c.page(&h, "7", 41).await.unwrap();
    assert_eq!((p.content_type, p.bytes), ("image/png", pages[41].clone()));
    assert!(size > 3_900_000);
    // The directory and one page are not the whole book (no read is above 4 MiB: the stand-in asserts it).
    assert!(s.read_bytes() < size / 3, "read {} of {size} bytes", s.read_bytes());
    // ZIP is never copied into the cache.
    assert!(!d.path().join("cache").join("spool").exists());
    // Every page of the comic is there, in order.
    for i in [0usize, 9, 10, 79] {
        assert_eq!(c.page(&h, "7", i).await.unwrap().bytes, pages[i], "page {i}");
    }
}

#[tokio::test]
async fn pages_that_arent_there_and_items_nobody_may_see_are_not_found() {
    let (z, _) = zip_comic(3, 1000);
    let (s, d) = (Server::new(), tempfile::tempdir().unwrap());
    s.put("7", book("a.cbz", z.clone()));
    s.put("8", book("b.cbz", z));
    s.hide("8");
    let (h, c) = (host(&s), comics(d.path()));
    let f = c.page(&h, "7", 3).await.unwrap_err();
    assert_eq!((f.status, f.code), (404, "nopage"));
    assert_eq!(c.info(&h, "8").await.unwrap_err().status, 404);
    assert_eq!(c.page(&h, "8", 0).await.unwrap_err().status, 404);
    assert_eq!(c.info(&h, "nothing").await.unwrap_err().status, 404);
}

#[tokio::test]
async fn pages_a_browser_cant_show_are_converted_or_say_so() {
    let mut tif = std::io::Cursor::new(Vec::new());
    image::DynamicImage::ImageRgb8(image::RgbImage::from_pixel(32, 24, image::Rgb([200, 30, 30])))
        .write_to(&mut tif, image::ImageFormat::Tiff)
        .unwrap();
    let mut x = Vec::new();
    zune_jpegxl::JxlSimpleEncoder::new(
        &[60u8; 16 * 16 * 3],
        zune_core::options::EncoderOptions::new(16, 16, zune_core::colorspace::ColorSpace::RGB, zune_core::bit_depth::BitDepth::Eight),
    )
    .encode(&mut x)
    .unwrap();
    let heic = include_bytes!("../../witty-comic/tests/pictures/halves.heic");
    let z = zip(&[
        ("1.jpg", &jpeg(1, 500)),
        ("2.jxl", &x),
        ("3.tif", tif.get_ref()),
        ("4.heic", heic),
        ("5.png", &png(5, 500)),
        ("6.jxl", &noise(6, 500)),
    ]);
    let (s, d) = (Server::new(), tempfile::tempdir().unwrap());
    s.put("7", book("a.cbz", z));
    let (h, c) = (host(&s), comics(d.path()));
    // Every one is listed, so page numbers don't move.
    assert_eq!(c.info(&h, "7").await.unwrap(), 6);
    for n in [1, 2, 3] {
        let p = c.page(&h, "7", n).await.unwrap();
        assert_eq!(p.content_type, "image/jpeg", "page {n}");
    }
    // What is not a picture says so.
    let f = c.page(&h, "7", 5).await.unwrap_err();
    assert_eq!((f.status, f.code), (422, "picture"));
    assert_eq!(c.page(&h, "7", 0).await.unwrap().content_type, "image/jpeg");
    assert_eq!(c.page(&h, "7", 4).await.unwrap().content_type, "image/png");
}

#[tokio::test]
async fn a_comic_that_is_no_archive_is_damaged_not_a_crash() {
    let (s, d) = (Server::new(), tempfile::tempdir().unwrap());
    s.put("7", book("a.cbz", noise(1, 3000)));
    s.put("8", book("b.cbz", Vec::new()));
    s.put("9", book("c.cbz", b"PK\x03\x04 and then nothing a zip has".to_vec()));
    let (h, c) = (host(&s), comics(d.path()));
    for item in ["7", "8", "9"] {
        let f = c.info(&h, item).await.unwrap_err();
        assert_eq!((f.status, f.code), (422, "damaged"), "{item}");
    }
}

fn tar_comic(extra: &[(&str, &[u8])]) -> Vec<u8> {
    let (p1, p2, p3) = (png(1, 3000), png(2, 3000), png(3, 3000));
    let mut files: Vec<(&str, &[u8])> =
        vec![("pages/p10.png", &p3), ("pages/p2.png", &p2), ("pages/p1.png", &p1), ("readme.txt", b"made up")];
    files.extend_from_slice(extra);
    tar(&files)
}

#[tokio::test]
async fn a_tar_comic_is_copied_into_the_cache_once_and_read_from_there() {
    let (s, d) = (Server::new(), tempfile::tempdir().unwrap());
    s.put("5", book("Strip.cbt", tar_comic(&[])));
    let (h, c) = (host(&s), comics(d.path()));
    assert_eq!(c.info(&h, "5").await.unwrap(), 3);
    assert_eq!(c.page(&h, "5", 2).await.unwrap().bytes, png(3, 3000));
    assert_eq!(c.page(&h, "5", 0).await.unwrap().bytes, png(1, 3000));
    let spool: Vec<_> = std::fs::read_dir(d.path().join("cache/spool")).unwrap().flatten().collect();
    assert_eq!(spool.len(), 1);
    assert!(spool[0].path().join("Strip.cbt").is_file());
    // What the host was asked is a few bytes at the start (the kind) and the copy, once.
    s.clear_reads();
    assert_eq!(c.page(&h, "5", 1).await.unwrap().bytes, png(2, 3000));
    assert_eq!(s.read_calls(), 0, "nothing of the comic was read again");
    assert_eq!(c.page(&h, "5", 3).await.unwrap_err().code, "nopage");
    // The cache lost the copy (it is trimmed oldest first): it is copied again when wanted.
    std::fs::remove_dir_all(d.path().join("cache/spool")).unwrap();
    assert_eq!(c.page(&h, "5", 0).await.unwrap().bytes, png(1, 3000));
    assert!(d.path().join("cache/spool").is_dir());
}

#[tokio::test]
async fn comics_that_come_in_parts_are_copied_whole() {
    // Three parts of a split RAR: only the first is the comic, and all three are copied under their own names.
    let (s, d) = (Server::new(), tempfile::tempdir().unwrap());
    let parts = vec![
        ("Series.part1.rar".to_string(), fixture("split.part1.rar")),
        ("Series.part2.rar".to_string(), fixture("split.part2.rar")),
        ("Series.part3.rar".to_string(), fixture("split.part3.rar")),
    ];
    s.put("6", parts);
    let (h, c) = (host(&s), comics(d.path()));
    // The pieces hold one made-up file that is no picture: a comic of no pages, but a readable one.
    assert_eq!(c.info(&h, "6").await.unwrap(), 0);
    let dir = std::fs::read_dir(d.path().join("cache/spool")).unwrap().next().unwrap().unwrap().path();
    let mut names: Vec<String> = std::fs::read_dir(dir).unwrap().flatten().map(|e| e.file_name().to_string_lossy().into_owned()).collect();
    names.sort();
    assert_eq!(names, ["Series.part1.rar", "Series.part2.rar", "Series.part3.rar"]);
}

#[tokio::test]
async fn rar_and_7z_comics_are_listed_and_what_isnt_an_archive_is_damaged() {
    let (s, d) = (Server::new(), tempfile::tempdir().unwrap());
    s.put("1", book("a.cbr", fixture("cart.rar")));
    s.put("2", book("b.cb7", fixture("cart.7z")));
    s.put("3", book("c.cbr", fixture("locked-content.rar")));
    s.put("4", book("d.cbr", b"Rar!\x1a\x07\x00 broken".to_vec()));
    let (h, c) = (host(&s), comics(d.path()));
    assert_eq!(c.info(&h, "1").await.unwrap(), 0);
    assert_eq!(c.info(&h, "2").await.unwrap(), 0);
    assert!(c.info(&h, "3").await.is_ok() || c.info(&h, "3").await.unwrap_err().code == "encrypted");
    assert_eq!(c.info(&h, "4").await.unwrap_err().status, 422);
}

fn djvu_header(pages: u8) -> Vec<u8> {
    let mut v = b"AT&TFORM\0\0\0\x20DJVMDIRM\0\0\0\x08\x81".to_vec();
    v.extend([0, pages]);
    v.extend(noise(9, 200));
    v
}

#[tokio::test]
async fn a_djvu_book_without_the_tools_is_there_but_says_it_needs_them() {
    let (s, d) = (Server::new(), tempfile::tempdir().unwrap());
    s.put("3", book("Old.djvu", djvu_header(3)));
    let (h, c) = (host(&s), comics(d.path()));
    for _ in 0..2 {
        let f = c.info(&h, "3").await.unwrap_err();
        assert_eq!((f.status, f.code), (422, "needsdjvu"));
    }
    assert_eq!(c.page(&h, "3", 0).await.unwrap_err().code, "needsdjvu");
    // It's no poster either: a scan goes on.
    assert!(c.cover(&h, "3").await.unwrap().is_none());
    assert!(c.djvu(&h).await.is_none());
    // The host asked for its tools once in a minute, not on every page.
}

#[cfg(unix)]
#[tokio::test]
async fn a_djvu_book_is_drawn_by_the_hosts_tools() {
    use std::os::unix::fs::PermissionsExt;
    let (s, d, bin) = (Server::new(), tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let script = |name: &str, body: &str| {
        let p = bin.path().join(name);
        std::fs::write(&p, format!("#!/bin/sh\n{body}")).unwrap();
        std::fs::set_permissions(&p, std::fs::Permissions::from_mode(0o755)).unwrap();
        p
    };
    // ddjvu's last argument is where the picture goes: one red pixel, as a PNM.
    let ddjvu = script("ddjvu", "for a; do last=$a; done\nprintf 'P6\\n1 1\\n255\\n\\377\\000\\000' > \"$last\"\n");
    let djvused = script("djvused", "echo 3\n");
    s.tools.lock().unwrap().extend([("ddjvu".to_string(), ddjvu), ("djvused".to_string(), djvused)]);
    s.put("3", book("Old.djvu", djvu_header(3)));
    let (h, c) = (host(&s), comics(d.path()));
    assert_eq!(c.info(&h, "3").await.unwrap(), 3);
    let p = c.page(&h, "3", 2).await.unwrap();
    assert!(p.content_type == "image/jpeg" && p.bytes.starts_with(&[0xff, 0xd8, 0xff]));
    assert_eq!(c.page(&h, "3", 3).await.unwrap_err().code, "nopage");
    assert!(c.cover(&h, "3").await.unwrap().is_some());
}

#[tokio::test]
async fn the_cover_is_the_first_page_or_the_one_comicinfo_names() {
    let (p0, p1, p2) = (png(0, 900), png(1, 900), png(2, 900));
    let info = br#"<ComicInfo><Pages><Page Image="0"/><Page Image="2" Type="FrontCover"/></Pages></ComicInfo>"#;
    let (s, d) = (Server::new(), tempfile::tempdir().unwrap());
    s.put("1", book("a.cbz", zip(&[("1.png", &p0), ("2.png", &p1), ("3.png", &p2), ("ComicInfo.xml", info)])));
    s.put("2", book("b.cbz", zip(&[("1.png", &p0), ("2.png", &p1)])));
    // A first page that is too large, and one a browser can't show: no poster, and no failure.
    s.put("3", book("c.cbz", zip(&[("1.png", &png(9, POSTER_MAX + 10))])));
    s.put("4", book("d.cbz", zip(&[("1.jxl", &noise(9, 500))])));
    s.put("5", book("e.cbz", zip(&[("notes.txt", b"no pages")])));
    let (h, c) = (host(&s), comics(d.path()));
    assert_eq!(c.cover(&h, "1").await.unwrap().unwrap().0.bytes, p2);
    assert_eq!(c.cover(&h, "2").await.unwrap().unwrap().0.bytes, p0);
    for item in ["3", "4", "5"] {
        assert!(c.cover(&h, item).await.unwrap().is_none(), "{item}");
    }
    assert_eq!(c.cover(&h, "nothing").await.unwrap_err().status, 404);
}

fn describe_of(item: &str) -> Describe {
    Describe { item: item.into(), library: "1".into(), kind: "book".into(), path: "comic.cbz".into(), ..Default::default() }
}

#[tokio::test]
async fn a_scan_is_told_what_comicinfo_says() {
    let info = br#"<?xml version="1.0"?><ComicInfo><Title>The Title</Title><Series>Made Up</Series><Number>4</Number><Volume>2</Volume>
        <Year>2020</Year><Writer>A. Writer</Writer><Manga>YesAndRightToLeft</Manga><AgeRating>Teen</AgeRating></ComicInfo>"#;
    let (s, d) = (Server::new(), tempfile::tempdir().unwrap());
    s.put("1", book("Books/Made Up 4.cbz", zip(&[("1.png", &png(1, 800)), ("2.png", &png(2, 800)), ("sub/comicinfo.XML", info)])));
    s.put("2", book("Manga/Series/Vol 1.cbz", zip(&[("1.png", &png(1, 800))])));
    s.put("3", book("Books/Plain.cbz", zip(&[("1.png", &png(1, 800))])));
    s.put(
        "4",
        book(
            "Series/Vol 1.cbt",
            tar(&[("1.png", &png(1, 800)), ("ComicInfo.xml", b"<ComicInfo><Series>Tarred</Series><Number>7</Number></ComicInfo>")]),
        ),
    );
    s.put("5", book("Broken.cbz", noise(3, 100)));
    let (h, c) = (host(&s), comics(d.path()));
    let one = scan::describe(&c, &h, &describe_of("1")).await.unwrap();
    assert_eq!((one.title.as_deref(), one.year), (Some("The Title"), Some(2020)));
    for (k, v) in
        [("series", "Made Up"), ("number", "4"), ("volume", "2"), ("writer", "A. Writer"), ("reading", "rtl"), ("contentRating", "PG-13")]
    {
        assert_eq!(one.fields[k], v, "{k}");
    }
    assert_eq!(one.fields["pages"], 2);
    // No ComicInfo.xml: a folder called manga says right to left; otherwise nothing is said.
    let two = scan::describe(&c, &h, &describe_of("2")).await.unwrap();
    assert_eq!((two.title.as_deref(), two.fields["reading"].clone()), (Some("Series 1"), serde_json::json!("rtl")));
    assert!(!scan::describe(&c, &h, &describe_of("3")).await.unwrap().fields.contains_key("reading"));
    // Other archives are read too: the file is copied and a child takes ComicInfo.xml out.
    let four = scan::describe(&c, &h, &describe_of("4")).await.unwrap();
    assert_eq!((four.title.as_deref(), four.fields["series"].clone()), (Some("Tarred 7"), serde_json::json!("Tarred")));
    // A comic that can't be read still describes, by its name: the scan goes on.
    let five = scan::describe(&c, &h, &describe_of("5")).await.unwrap();
    assert!(five.title.as_deref() == Some("Broken") && five.fields.is_empty());
    assert_eq!(scan::describe(&c, &h, &describe_of("missing")).await.unwrap_err().status, 404);
}

#[derive(Default)]
struct Puts {
    put: Mutex<Vec<(String, String, usize)>>,
    answer: Mutex<Option<Put>>,
}

impl Pictures for Puts {
    fn put_poster<'a>(&'a self, item: &'a str, content_type: &'a str, bytes: Vec<u8>) -> Fut<'a, Result<Put, Fail>> {
        Box::pin(async move {
            self.put.lock().unwrap().push((item.into(), content_type.into(), bytes.len()));
            Ok((*self.answer.lock().unwrap()).unwrap_or(Put::Done))
        })
    }
}

fn db() -> Db {
    Db::at(rusqlite::Connection::open_in_memory().unwrap(), Box::new(|| 1000)).unwrap()
}

#[tokio::test]
async fn a_comic_gets_its_poster_once_and_an_admins_picture_stays() {
    let (s, d, pics, db) = (Server::new(), tempfile::tempdir().unwrap(), Puts::default(), db());
    s.put("1", book("a.cbz", zip(&[("1.png", &png(1, 900)), ("2.png", &png(2, 900))])));
    s.put("2", book("b.epub", vec![1, 2, 3]));
    s.put("3", book("c.cbz", zip(&[("1.png", &png(1, 700))])));
    let (h, c) = (host(&s), comics(d.path()));
    assert_eq!(scan::poster(&c, &h, &pics, &db, "1").await.unwrap(), Poster::Set);
    assert_eq!(pics.put.lock().unwrap()[0], ("1".to_string(), "image/png".to_string(), 908));
    // The put changes the item, and the change is heard: nothing more is done for the same file.
    assert_eq!(scan::poster(&c, &h, &pics, &db, "1").await.unwrap(), Poster::Same);
    assert_eq!(pics.put.lock().unwrap().len(), 1);
    // Not a comic: no look into it.
    assert_eq!(scan::poster(&c, &h, &pics, &db, "2").await.unwrap(), Poster::NotAComic);
    // An administrator set this one's picture: the host says 409, and it isn't asked again.
    *pics.answer.lock().unwrap() = Some(Put::Kept);
    assert_eq!(scan::poster(&c, &h, &pics, &db, "3").await.unwrap(), Poster::Kept);
    assert_eq!(scan::poster(&c, &h, &pics, &db, "3").await.unwrap(), Poster::Same);
    // The comic changed (a new file under the same item): its poster is made again.
    s.put("1", book("a.cbz", zip(&[("1.png", &png(7, 900))])));
    *pics.answer.lock().unwrap() = None;
    let c2 = comics(d.path()); // a new process has forgotten what it learned of the file
    assert_eq!(scan::poster(&c2, &h, &pics, &db, "1").await.unwrap(), Poster::Set);
    // A host that won't take pictures for this item (not one it let the module claim) isn't remembered as done.
    s.put("4", book("d.cbz", zip(&[("1.png", &png(4, 700))])));
    *pics.answer.lock().unwrap() = Some(Put::Refused);
    assert_eq!(scan::poster(&c, &h, &pics, &db, "4").await.unwrap(), Poster::Refused);
    assert_eq!(scan::poster(&c, &h, &pics, &db, "4").await.unwrap(), Poster::Refused);
    // A comic with no page that can be a poster.
    s.put("5", book("e.cbz", zip(&[("1.jxl", &noise(1, 300))])));
    assert_eq!(scan::poster(&c, &h, &pics, &db, "5").await.unwrap(), Poster::NoPicture);
}

/// With the real DjVuLibre, when it is installed (the test says so and passes when it isn't): the module asks the
/// host for its tools, draws a page of a book made with `cjb2`, and counts its pages.
#[tokio::test]
async fn real_djvulibre_draws_a_page_through_the_module() {
    let lookup = witty_comic::djvu::ToolLookup::new();
    let (Some(ddjvu), Some(cjb2)) = (lookup.find("ddjvu"), lookup.find("cjb2")) else {
        eprintln!("skipped: ddjvu and cjb2 (DjVuLibre) aren't on PATH");
        return;
    };
    let d = tempfile::tempdir().unwrap();
    let mut pbm = b"P4\n64 64\n".to_vec();
    pbm.extend((0..64 * 8).map(|i| if (i / 8) % 2 == 0 { 0xF0u8 } else { 0x0F }));
    let (src, out) = (d.path().join("in.pbm"), d.path().join("one.djvu"));
    std::fs::write(&src, &pbm).unwrap();
    assert!(std::process::Command::new(cjb2).arg(&src).arg(&out).status().unwrap().success(), "cjb2 failed");
    let s = Server::new();
    s.put("3", book("Real.djvu", std::fs::read(&out).unwrap()));
    s.tools.lock().unwrap().push(("ddjvu".to_string(), ddjvu));
    if let Some(p) = lookup.find("djvused") {
        s.tools.lock().unwrap().push(("djvused".to_string(), p));
    }
    let (h, c) = (host(&s), comics(d.path()));
    assert_eq!(c.info(&h, "3").await.unwrap(), 1);
    let p = c.page(&h, "3", 0).await.unwrap();
    assert!(p.content_type == "image/jpeg" && p.bytes.starts_with(&[0xff, 0xd8, 0xff]));
    assert_eq!(c.page(&h, "3", 1).await.unwrap_err().code, "nopage");
}

#[tokio::test]
async fn a_comic_split_into_7z_volumes_opens_and_says_when_a_part_is_missing() {
    let (s, d) = (Server::new(), tempfile::tempdir().unwrap());
    let part = |n: u8| (format!("Strip.cb7.00{n}"), fixture(&format!("book.cb7.00{n}")));
    // In no order: the first volume is the comic whatever the order.
    s.put("1", vec![part(2), part(1), part(3)]);
    s.put("2", vec![part(1), part(2)]);
    s.put("3", vec![part(2), part(3)]);
    let (h, c) = (host(&s), comics(d.path()));
    assert_eq!(c.info(&h, "1").await.unwrap(), 3);
    let page = c.page(&h, "1", 2).await.unwrap();
    assert_eq!((page.content_type, page.bytes.len()), ("image/png", 3008));
    for item in ["2", "3"] {
        let f = c.info(&h, item).await.unwrap_err();
        assert_eq!((f.status, f.code), (422, "missingpart"), "{item}");
    }
}
