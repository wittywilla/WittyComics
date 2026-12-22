// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! What the bookshelf ([`crate::shelf`], [`crate::sources`]) needs to know of this module: its name,
//! the formats it reads, and the words for its comics. The rest of the shelf is the same in every
//! reader module.

use crate::comics;
use crate::model::Fail;
use crate::scan;
use crate::state::State;

/// The module's id: its fields, sources, commands and pages begin with it.
pub const MODULE: &str = "wittycomics";
/// The module's name.
pub const NAME: &str = "WittyComics";
/// The kinds of item its comics are.
pub const KINDS: &[&str] = &[scan::BOOK_KIND, scan::COMIC_KIND];
/// One of its comics, and more of them.
pub const NOUN: (&str, &str) = ("comic", "comics");
/// The field with who wrote it.
pub const AUTHOR_FIELD: &str = "writer";
/// What the person who wrote it is called.
pub const AUTHOR: &str = "Writer";
/// The field with what it is about.
pub const ABOUT_FIELD: &str = "summary";
/// The field with how long it is, and one of those and more.
pub const LENGTH: (&str, &str, &str) = ("pages", "page", "pages");
/// The picture that stands for one with no cover.
pub const ICON: &str = "comic";

/// The format of a file the module reads.
pub fn format_id(name: &str) -> Option<&'static str> {
    let low = name.to_lowercase();
    let low = low.strip_suffix(".001").unwrap_or(&low);
    if low.ends_with(".djv") {
        return Some("djvu");
    }
    comics::FORMATS.into_iter().find(|f| low.strip_suffix(f).is_some_and(|rest| rest.ends_with('.')))
}

/// What a format is called.
pub fn format_name(id: &str) -> &'static str {
    match id {
        "cbz" => "CBZ",
        "cbr" => "CBR",
        "cb7" => "CB7",
        "cbt" => "CBT",
        "djvu" => "DjVu",
        _ => "Other",
    }
}

/// Where a comic is in its series, in words.
pub fn place_words(number: &str, volume: &str) -> String {
    match (number, volume) {
        ("", "") => String::new(),
        ("", v) => format!("Volume {v}"),
        (n, "") => format!("No. {n}"),
        (n, v) => format!("Volume {v}, no. {n}"),
    }
}

/// One of a person's notes, as the pages and the export show it.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Mark {
    /// Its number.
    pub id: i64,
    /// `bookmark`, `highlight` or `ink`.
    pub kind: String,
    /// The page it is on, from 0.
    pub chapter: i64,
    /// What it quotes.
    pub quote: String,
    /// What the person wrote.
    pub note: String,
    /// Its colour.
    pub color: String,
}

/// The person's notes in a comic, in the order of its pages.
pub fn marks(state: &State, user: &str, item: &str) -> Result<Vec<Mark>, Fail> {
    let notes = state.db()?.annotations(user, item)?;
    Ok(notes
        .into_iter()
        .map(|n| Mark { id: n.id, kind: n.kind, chapter: n.chapter, quote: n.quote, note: n.note, color: n.color })
        .collect())
}

/// Removes one of the person's notes.
pub fn remove_mark(state: &State, user: &str, item: &str, id: i64) -> Result<(), Fail> {
    Ok(state.db()?.delete_annotation(user, item, id)?)
}

/// What a page is called.
pub fn chapter_words(chapter: i64) -> String {
    format!("Page {}", chapter + 1)
}
