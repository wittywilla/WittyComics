// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! What a comic says about itself, made into what a library keeps of it: its ComicInfo.xml, and where that says
//! nothing of its series, its file's name and where it is kept.

use crate::comicinfo::ComicInfo;
use crate::named;
use serde_json::{Value, json};
use std::collections::BTreeMap;

/// What a library keeps of a comic.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Described {
    /// The title.
    pub title: Option<String>,
    /// The year.
    pub year: Option<i64>,
    /// The other fields; what isn't known is left out.
    pub fields: BTreeMap<String, Value>,
}

/// Whether a folder of the path is called manga, as a hint that it reads right to left.
pub fn in_manga_folder(path: &str) -> bool {
    let mut parts: Vec<&str> = path.split(['/', '\\']).collect();
    parts.pop(); // the file's own name
    parts.iter().any(|p| p.eq_ignore_ascii_case("manga"))
}

/// The fields of a comic at `path`. `manga` says a folder of it is called manga ([`in_manga_folder`]).
pub fn describe(info: &ComicInfo, path: &str, manga: bool) -> Described {
    let mut fields: BTreeMap<String, Value> = info.fields().into_iter().collect();
    let name = named::parse(path);
    // The name's number is one of the name's series: it says nothing beside another.
    if info.series.is_empty() {
        for (field, value) in [("series", &name.series), ("number", &name.number), ("volume", &name.volume)] {
            if !value.is_empty() && !fields.contains_key(field) {
                fields.insert(field.into(), json!(value));
            }
        }
    }
    let title = info.display_title().or(Some(name.title).filter(|t| !t.is_empty()));
    if !fields.contains_key("reading") && manga {
        fields.insert("reading".into(), json!("rtl"));
    }
    Described { title, year: info.year.or(name.year), fields }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_folder_called_manga_is_right_to_left_and_a_file_is_not_a_folder() {
        assert!(in_manga_folder("Books/Manga/Series/vol1.cbz"));
        assert!(in_manga_folder("manga\\a.cbz"));
        assert!(!in_manga_folder("manga.cbz"));
        assert!(!in_manga_folder("Books/Comics/a.cbz"));
        assert!(!in_manga_folder("Books/mangaka/a.cbz"));
    }
}
