// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

#![allow(missing_docs)]

//! What bounds reading a DjVu book: how large a file is read, and what a damaged or missing one says.

use witty_comic::djvu::{Djvu, MAX_DJVU};
use witty_comic::{Cancel, Error, Runner};

#[test]
fn a_file_over_the_limit_is_not_read() {
    let d = tempfile::tempdir().unwrap();
    let p = d.path().join("huge.djvu");
    std::fs::File::create(&p).unwrap().set_len(MAX_DJVU + 1).unwrap();
    assert_eq!(Djvu::new(Runner::InProcess).pages(&p, &Cancel::new()).unwrap_err(), Error::TooBig);
}

#[test]
fn a_damaged_book_is_said_to_be_and_leaves_nothing_behind() {
    let d = tempfile::tempdir().unwrap();
    let p = d.path().join("bad.djvu");
    std::fs::write(&p, b"AT&TFORM\0\0\0\x20DJVMDIRM").unwrap();
    let djvu = Djvu::new(Runner::InProcess);
    assert_eq!(djvu.pages(&p, &Cancel::new()).unwrap_err(), Error::Damaged);
    let cache = d.path().join("cache");
    assert!(djvu.page_file(&cache, "k", &p, 0, &Cancel::new()).is_err());
    let left = std::fs::read_dir(witty_comic::comic_dir(&cache, "k")).unwrap().count();
    assert_eq!(left, 0);
}

#[test]
fn a_cancelled_read_starts_nothing() {
    let d = tempfile::tempdir().unwrap();
    let p = d.path().join("a.djvu");
    std::fs::write(&p, b"AT&TFORM").unwrap();
    let cancel = Cancel::new();
    cancel.cancel();
    assert_eq!(Djvu::new(Runner::InProcess).pages(&p, &cancel).unwrap_err(), Error::Cancelled);
}
