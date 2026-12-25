// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

use crate::MAX_COMIC_PAGES;
use std::cmp::Ordering;
use std::collections::HashMap;
use std::sync::Mutex;
use std::time::SystemTime;

/// The extension, with its dot, lower case, of the last part of a name.
pub(crate) fn ext_of(name: &str) -> &str {
    let base = name.rsplit('/').next().unwrap_or(name);
    match base.rfind('.') {
        Some(i) => &base[i..],
        None => "",
    }
}

/// Whether a lower-cased name has the extension of a picture: the kinds that pages come in.
pub fn comic_page_ext(low: &str) -> bool {
    matches!(
        ext_of(low),
        ".jpg"
            | ".jpeg"
            | ".jfif"
            | ".png"
            | ".webp"
            | ".gif"
            | ".avif"
            | ".bmp"
            | ".jxl"
            | ".tif"
            | ".tiff"
            | ".heic"
            | ".heif"
            | ".jp2"
            | ".j2k"
            | ".j2c"
            | ".jpf"
    )
}

/// Whether a page's name is one of the kinds a browser shows as it is. Pages of other kinds
/// (JPEG XL, TIFF, HEIC, JPEG 2000) are converted (see `convert`).
pub fn is_web_page(name: &str) -> bool {
    matches!(ext_of(&name.to_lowercase()), ".jpg" | ".jpeg" | ".jfif" | ".png" | ".webp" | ".gif" | ".avif" | ".bmp")
}

/// Sorts the pictures of an archive's entry names into reading order, leaving out what
/// archivers and desktops leave behind, and stopping at [`MAX_COMIC_PAGES`].
pub fn page_names<I, S>(names: I) -> Vec<String>
where
    I: IntoIterator<Item = S>,
    S: AsRef<str>,
{
    let mut pages: Vec<String> = Vec::new();
    for n in names {
        let n = n.as_ref();
        let low = n.to_lowercase();
        let base = low.rsplit('/').next().unwrap_or(&low);
        // What archivers leave behind, and small copies of pages kept beside them.
        let aside = low.split('/').rev().skip(1).any(|d| matches!(d, "__macosx" | "@eadir" | "thumbs" | "thumbnails"));
        let small = matches!(base.split('.').next(), Some("thumb" | "thumbnail"));
        if aside || small || low.contains("/.") || base.starts_with('.') {
            continue;
        }
        if comic_page_ext(&low) {
            pages.push(n.to_string());
        }
        if pages.len() >= MAX_COMIC_PAGES {
            break;
        }
    }
    pages.sort_by(|a, b| order(a, b));
    pages
}

/// [`page_names`] for a ZIP's entries: folders are left out and the cap on pages applies before
/// the hidden files are, as it always did.
pub fn zip_page_names<I, S>(names: I) -> Vec<String>
where
    I: IntoIterator<Item = S>,
    S: AsRef<str>,
{
    let mut picked: Vec<String> = Vec::new();
    for n in names {
        let n = n.as_ref();
        if !n.ends_with('/') && comic_page_ext(&n.to_lowercase()) {
            picked.push(n.to_string());
        }
        if picked.len() >= MAX_COMIC_PAGES {
            break;
        }
    }
    page_names(picked)
}

fn order(a: &str, b: &str) -> Ordering {
    if natural_less(a, b) {
        Ordering::Less
    } else if natural_less(b, a) {
        Ordering::Greater
    } else {
        Ordering::Equal
    }
}

fn digits_prefix(s: &[u8]) -> usize {
    s.iter().take_while(|b| b.is_ascii_digit()).count()
}

fn number(s: &[u8]) -> u64 {
    s.iter().fold(0u64, |n, d| n.saturating_mul(10).saturating_add(u64::from(d - b'0')))
}

/// Compares strings with numbers in numeric order (`p2` before `p10`) and letters without
/// regard to case.
pub fn natural_less(a: &str, b: &str) -> bool {
    let (mut a, mut b) = (a.as_bytes(), b.as_bytes());
    while !a.is_empty() && !b.is_empty() {
        let (ai, bi) = (digits_prefix(a), digits_prefix(b));
        if ai > 0 && bi > 0 {
            let (na, nb) = (number(&a[..ai]), number(&b[..bi]));
            if na != nb {
                return na < nb;
            }
            a = &a[ai..];
            b = &b[bi..];
            continue;
        }
        let (ca, cb) = (a[0].to_ascii_lowercase(), b[0].to_ascii_lowercase());
        if ca != cb {
            return ca < cb;
        }
        a = &a[1..];
        b = &b[1..];
    }
    a.len() < b.len()
}

/// How many page lists a [`ListCache`] keeps before it starts over.
pub const LIST_CACHE_ENTRIES: usize = 64;

/// Page lists kept by file and modification time, so a reader that asks with each page turned
/// doesn't read an archive's directory each time.
#[derive(Default)]
pub struct ListCache {
    lists: Mutex<HashMap<String, (SystemTime, Vec<String>)>>,
}

impl ListCache {
    /// An empty cache.
    pub fn new() -> Self {
        Self::default()
    }

    /// The list kept for a key if it was kept for this modification time.
    pub fn get(&self, key: &str, mtime: SystemTime) -> Option<Vec<String>> {
        let lists = self.lists.lock().unwrap_or_else(|e| e.into_inner());
        lists.get(key).filter(|(t, _)| *t == mtime).map(|(_, p)| p.clone())
    }

    /// Keeps a list.
    pub fn put(&self, key: &str, mtime: SystemTime, pages: Vec<String>) {
        let mut lists = self.lists.lock().unwrap_or_else(|e| e.into_inner());
        if lists.len() >= LIST_CACHE_ENTRIES {
            lists.clear();
        }
        lists.insert(key.to_string(), (mtime, pages));
    }
}

#[cfg(test)]
mod first_page_tests {
    #[test]
    fn the_first_page_is_the_first_picture_in_natural_order() {
        let names = [
            "__MACOSX/a/000.jpg",
            "a/__MACOSX/000.jpg",
            "Thumbs/000.jpg",
            "a/thumbnail.jpg",
            ".hidden.jpg",
            "ComicInfo.xml",
            "a/10.jpg",
            "a/2.jpg",
        ];
        assert_eq!(super::page_names(names), ["a/2.jpg", "a/10.jpg"]);
    }
}
