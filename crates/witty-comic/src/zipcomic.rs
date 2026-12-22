// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

use crate::archive::{io_err, zip_err};
use crate::error::{Error, Result};
use crate::picture::Page;
use crate::picture::picture_size;
use crate::source::{Cursor, RandomAccess, read_exact_at};
use crate::{MAX_ENTRIES, MAX_NAME_LEN, MAX_PAGE_ANSWER, zip_page_names};
use std::io::Read;

/// The end-of-directory record is within this many bytes of a ZIP's end: its own 22 and a comment
/// of at most 65535.
const EOCD_SEARCH: u64 = 22 + 65_535;

/// Refuses a ZIP before anything allocates for it: the record at its end says how many entries
/// follow, and how much room they take.
pub(crate) fn check_zip_directory<S: RandomAccess + ?Sized>(src: &S) -> Result<()> {
    let len = src.len()?;
    if len < 22 {
        return Err(Error::Damaged);
    }
    let take = len.min(EOCD_SEARCH);
    let start = len - take;
    let mut tail = vec![0u8; take as usize];
    read_exact_at(src, start, &mut tail)?;
    let at = (0..=tail.len() - 22).rev().find(|&i| &tail[i..i + 4] == b"PK\x05\x06").ok_or(Error::Damaged)?;
    let rec = &tail[at..];
    let mut entries = u64::from(u16::from_le_bytes([rec[10], rec[11]]));
    let mut size = u64::from(u32::from_le_bytes([rec[12], rec[13], rec[14], rec[15]]));
    if entries == 0xFFFF || size == 0xFFFF_FFFF {
        let pos = start + at as u64;
        if pos < 20 {
            return Err(Error::Damaged);
        }
        let mut loc = [0u8; 20];
        read_exact_at(src, pos - 20, &mut loc)?;
        if &loc[..4] != b"PK\x06\x07" {
            return Err(Error::Damaged);
        }
        let off = u64::from_le_bytes(loc[8..16].try_into().map_err(|_| Error::Damaged)?);
        let mut z64 = [0u8; 56];
        read_exact_at(src, off, &mut z64)?;
        if &z64[..4] != b"PK\x06\x06" {
            return Err(Error::Damaged);
        }
        entries = u64::from_le_bytes(z64[32..40].try_into().map_err(|_| Error::Damaged)?);
        size = u64::from_le_bytes(z64[40..48].try_into().map_err(|_| Error::Damaged)?);
    }
    if entries > MAX_ENTRIES as u64 || size > (MAX_ENTRIES * (46 + MAX_NAME_LEN + 1024)) as u64 {
        return Err(Error::TooMany);
    }
    Ok(())
}

/// A comic in a ZIP (whatever its name says: `.cbz`, or a `.cbr` that is really a ZIP), read in
/// place: its directory is read once, and a page is read when it is asked for.
pub struct ZipComic<S: RandomAccess> {
    zip: zip::ZipArchive<Cursor<S>>,
    pages: Vec<String>,
}

impl<S: RandomAccess> ZipComic<S> {
    /// Opens the directory of a ZIP and lists its pages in reading order.
    pub fn open(src: S) -> Result<Self> {
        check_zip_directory(&src)?;
        let zip = zip::ZipArchive::new(Cursor::new(src)?).map_err(|e| zip_err(&e))?;
        // Names come from the directory already read: asking for each entry would seek to its
        // local header, all over the file.
        let names: Vec<String> = zip.file_names().filter_map(|n| n.ok().map(|n| n.into_owned())).collect();
        Ok(ZipComic { pages: zip_page_names(names), zip })
    }

    /// The pages' names, in reading order.
    pub fn pages(&self) -> &[String] {
        &self.pages
    }

    /// Reads the first entry of the directory (pages or not) whose name `want` accepts, up to
    /// `max` bytes: for the one small file a comic may carry besides its pages (ComicInfo.xml).
    /// `Ok(None)` when no entry has such a name; an entry above `max` is [`Error::TooBig`].
    pub fn read_named(&mut self, want: impl Fn(&str) -> bool, max: u64) -> Result<Option<Vec<u8>>> {
        let Some(name) = self.zip.file_names().filter_map(|n| n.ok()).find(|n| !n.ends_with('/') && want(n)).map(|n| n.into_owned()) else {
            return Ok(None);
        };
        let idx = self.zip.index_for_name(&name).ok_or(Error::NoSuchPage)?;
        let f = self.zip.by_index(idx).map_err(|e| zip_err(&e))?;
        if f.size() > max {
            return Err(Error::TooBig);
        }
        let mut bytes = Vec::with_capacity(f.size() as usize);
        f.take(max + 1).read_to_end(&mut bytes).map_err(|e| io_err(&e))?;
        if bytes.len() as u64 > max {
            return Err(Error::TooBig);
        }
        Ok(Some(bytes))
    }

    /// The width and height of page `n`, reading no more of it than it takes to know. None: it doesn't say.
    pub fn page_size(&mut self, n: usize) -> Result<Option<(u32, u32)>> {
        let name = self.pages.get(n).ok_or(Error::NoSuchPage)?.clone();
        let idx = self.zip.index_for_name(&name).ok_or(Error::NoSuchPage)?;
        let mut f = self.zip.by_index(idx).map_err(|e| zip_err(&e))?;
        let mut start = Vec::new();
        // Most pictures say it at once; a camera's can have a large block before it.
        for most in [4 << 10, 64 << 10, 1 << 20] {
            let more = most - start.len() as u64;
            Read::by_ref(&mut f).take(more).read_to_end(&mut start).map_err(|e| io_err(&e))?;
            if let Some(size) = picture_size(&start) {
                return Ok(Some(size));
            }
        }
        Ok(None)
    }

    /// Reads page `n` (counting from 0): its bytes as they are in the comic and its content
    /// type, from its bytes. Pages above [`MAX_PAGE_ANSWER`] are [`Error::PageTooBig`], and
    /// anything that isn't a JPEG, PNG, GIF, WebP, AVIF or BMP is [`Error::Picture`].
    pub fn read_page(&mut self, n: usize) -> Result<Page> {
        let name = self.pages.get(n).ok_or(Error::NoSuchPage)?.clone();
        let idx = self.zip.index_for_name(&name).ok_or(Error::NoSuchPage)?;
        let f = self.zip.by_index(idx).map_err(|e| zip_err(&e))?;
        if f.size() > MAX_PAGE_ANSWER {
            return Err(Error::PageTooBig);
        }
        let mut bytes = Vec::with_capacity(f.size() as usize);
        let mut f = f.take(MAX_PAGE_ANSWER + 1);
        f.read_to_end(&mut bytes).map_err(|e| io_err(&e))?;
        Page::new(bytes)
    }
}
