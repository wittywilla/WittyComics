// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! The names of the comics this crate reads.

/// The formats the reader view opens.
pub const FORMATS: [&str; 5] = ["cbz", "cbr", "cb7", "cbt", "djvu"];

/// The file name endings the scan claims: the formats, and `.djv`, which DjVu books also use.
pub const EXTENSIONS: [&str; 7] = [".cbz", ".cbr", ".cb7", ".cb7.001", ".cbt", ".djvu", ".djv"];

/// Whether a file name has one of the endings of a comic.
pub fn is_comic_name(name: &str) -> bool {
    let low = name.to_lowercase();
    EXTENSIONS.iter().any(|e| low.ends_with(e))
}

/// The format of a file this crate reads.
pub fn format_id(name: &str) -> Option<&'static str> {
    let low = name.to_lowercase();
    let low = low.strip_suffix(".001").unwrap_or(&low);
    if low.ends_with(".djv") {
        return Some("djvu");
    }
    FORMATS.into_iter().find(|f| low.strip_suffix(f).is_some_and(|rest| rest.ends_with('.')))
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
