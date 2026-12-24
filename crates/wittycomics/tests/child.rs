// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
#![allow(missing_docs)]

//! The module's own program as the child that takes TAR, RAR and 7-Zip comics apart: the comic crate
//! starts it with its worker argument, and it must do that and nothing else.

mod common;

use common::*;
use witty_comic::Runner;
use wittycomics::comics::Comics;

fn comics(dir: &std::path::Path) -> Comics {
    Comics::new(Some(dir.join("cache")), Runner::Child { exe: env!("CARGO_BIN_EXE_wittycomics").into() })
}

#[tokio::test]
async fn a_tar_comic_is_taken_apart_by_the_modules_own_program() {
    let pages: Vec<Vec<u8>> = (0..12).map(|i| png(i, 2000 + i as usize)).collect();
    let names: Vec<String> = (1..=12).map(|i| format!("p{i}.png")).collect();
    let files: Vec<(&str, &[u8])> = names.iter().zip(&pages).map(|(n, p)| (n.as_str(), p.as_slice())).collect();
    let (s, d) = (Server::new(), tempfile::tempdir().unwrap());
    s.put("5", vec![("Strip.cbt".into(), tar(&files))]);
    s.put(
        "6",
        vec![("Strip.cbt".into(), tar(&[("ComicInfo.xml", b"<ComicInfo><Series>Made Up</Series></ComicInfo>"), ("a.png", &drawing(100))]))],
    );
    let (h, c) = (host(&s), comics(d.path()));
    assert_eq!(c.info(&h, "5").await.unwrap(), 12);
    for i in [0usize, 5, 11, 3] {
        assert_eq!(c.page(&h, "5", i).await.unwrap().bytes, pages[i], "page {i}");
    }
    assert_eq!(c.page(&h, "5", 12).await.unwrap_err().code, "nopage");
    // ComicInfo.xml of a TAR comes out through the child too, and so does its cover.
    assert_eq!(c.comic_info(&h, "6").await.unwrap().unwrap().series, "Made Up");
    assert_eq!(tone(&c.cover(&h, "6").await.unwrap().unwrap().0.bytes), 100);
}
