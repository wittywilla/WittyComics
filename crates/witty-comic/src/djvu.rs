// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! DjVu books, read by `djvu-rs`, a decoder written in Rust that is part of this program: nothing has to be
//! installed. A book is untrusted, so it is counted and drawn where other hostile files are read: in the worker,
//! a child of its own with time and memory bounds ([`Runner::Child`]). Drawing is limited to [`DRAWS_AT_ONCE`]
//! at a time, for everyone who can open the book. A book split over several files isn't read.

use crate::cache::{comic_dir, trim_cache};
use crate::error::{Error, Result};
use crate::names::ListCache;
use crate::proc::Cancel;
use crate::unpacked::Runner;
use crate::{DRAWS_AT_ONCE, MAX_COMIC_CACHE, MAX_COMIC_PAGES, MAX_PAGE_ANSWER, worker};
use djvu_rs::DjVuDocument;
use djvu_rs::djvu_document::DocError;
use djvu_rs::djvu_render::{RenderOptions, render_pixmap};
use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::{Condvar, Mutex};
use std::time::Duration;

/// How long counting a book's pages may take.
pub const COUNT_TIMEOUT: Duration = Duration::from_secs(30);
/// How long drawing one page may take.
pub const DRAW_TIMEOUT: Duration = Duration::from_secs(2 * 60);
/// The box a page is drawn to fit in.
pub const DRAW_SIZE: (u32, u32) = (2000, 2800);
/// The largest DjVu file that is read.
pub const MAX_DJVU: u64 = 1 << 30;
/// The quality pages are encoded at, from 1 to 100.
pub const JPEG_QUALITY: u8 = 90;

fn doc_error(e: DocError) -> Error {
    match e {
        DocError::NoResolver => Error::MissingPart,
        _ => Error::Damaged,
    }
}

fn read_book(path: &Path) -> Result<Vec<u8>> {
    let f = fs::File::open(path)?;
    if f.metadata()?.len() > MAX_DJVU {
        return Err(Error::TooBig);
    }
    let mut bytes = Vec::new();
    f.take(MAX_DJVU + 1).read_to_end(&mut bytes)?;
    Ok(bytes)
}

/// Counts a book's pages, in this process.
pub(crate) fn count_pages(path: &Path) -> Result<usize> {
    let n = DjVuDocument::parse(&read_book(path)?).map_err(doc_error)?.page_count();
    Ok(n.min(MAX_COMIC_PAGES))
}

/// The width and height of every page as it is drawn, in this process.
pub(crate) fn measure_pages(path: &Path) -> Result<Vec<(u32, u32)>> {
    let doc = DjVuDocument::parse(&read_book(path)?).map_err(doc_error)?;
    (0..doc.page_count().min(MAX_COMIC_PAGES))
        .map(|n| {
            let page = doc.page(n).map_err(doc_error)?;
            let options = RenderOptions::fit_to_box(page, DRAW_SIZE.0, DRAW_SIZE.1);
            Ok((options.width, options.height))
        })
        .collect()
}

/// Draws page `page` (from 0) as a JPEG into `out`, in this process.
pub(crate) fn draw_page(path: &Path, page: usize, out: &Path) -> Result<()> {
    use jpeg_encoder::{ColorType, Encoder};
    let doc = DjVuDocument::parse(&read_book(path)?).map_err(doc_error)?;
    if page >= doc.page_count() {
        return Err(Error::NoSuchPage);
    }
    let page = doc.page(page).map_err(doc_error)?;
    let options = RenderOptions::fit_to_box(page, DRAW_SIZE.0, DRAW_SIZE.1);
    let picture = render_pixmap(page, &options).map_err(|_| Error::Damaged)?;
    let (w, h) = (u16::try_from(picture.width), u16::try_from(picture.height));
    let (Ok(w), Ok(h)) = (w, h) else { return Err(Error::TooBig) };
    let mut jpeg = Vec::new();
    Encoder::new(&mut jpeg, JPEG_QUALITY).encode(&picture.data, w, h, ColorType::Rgba).map_err(|_| Error::Damaged)?;
    if jpeg.len() as u64 > MAX_PAGE_ANSWER {
        return Err(Error::PageTooBig);
    }
    fs::write(out, jpeg)?;
    Ok(())
}

/// A turn at drawing or counting: a semaphore, waited for as long as someone is still waiting
/// for the page.
struct Turns {
    free: Mutex<usize>,
    cv: Condvar,
}

struct Turn<'a>(&'a Turns);

impl Turns {
    fn take(&self, cancel: &Cancel) -> Result<Turn<'_>> {
        let mut free = self.free.lock().unwrap_or_else(|e| e.into_inner());
        loop {
            if cancel.is_cancelled() {
                return Err(Error::Cancelled);
            }
            if *free > 0 {
                *free -= 1;
                return Ok(Turn(self));
            }
            free = self.cv.wait_timeout(free, Duration::from_millis(50)).unwrap_or_else(|e| e.into_inner()).0;
        }
    }
}

impl Drop for Turn<'_> {
    fn drop(&mut self) {
        *self.0.free.lock().unwrap_or_else(|e| e.into_inner()) += 1;
        self.0.cv.notify_one();
    }
}

/// The DjVu reader: one is kept for the whole program, since the turns it hands out are what
/// bounds the books being read at once.
pub struct Djvu {
    runner: Runner,
    turns: Turns,
    lists: ListCache,
}

impl Djvu {
    /// A reader that decodes where `runner` says.
    pub fn new(runner: Runner) -> Self {
        Self::with_draws_at_once(runner, DRAWS_AT_ONCE)
    }

    /// A reader with its own bound on pages read at once.
    pub fn with_draws_at_once(runner: Runner, n: usize) -> Self {
        Djvu { runner, turns: Turns { free: Mutex::new(n.max(1)), cv: Condvar::new() }, lists: ListCache::new() }
    }

    /// How many pages a book has. The answer is kept for as long as the file keeps its modification time,
    /// since a reader asks with each page turned.
    pub fn pages(&self, path: &Path, cancel: &Cancel) -> Result<usize> {
        let mtime = fs::metadata(path)?.modified().ok();
        let key = path.to_string_lossy();
        if let Some(t) = mtime
            && let Some(p) = self.lists.get(&key, t)
        {
            return Ok(p.len());
        }
        let _turn = self.turns.take(cancel)?;
        let abs = std::path::absolute(path)?;
        let n = match &self.runner {
            Runner::InProcess => count_pages(&abs)?,
            Runner::Child { exe } => worker::count_djvu_in_child(exe, &abs, cancel)?.min(MAX_COMIC_PAGES),
        };
        if let Some(t) = mtime {
            self.lists.put(&key, t, page_list(n));
        }
        Ok(n)
    }

    /// The width and height of every page as it is drawn.
    pub fn sizes(&self, path: &Path, cancel: &Cancel) -> Result<Vec<(u32, u32)>> {
        let _turn = self.turns.take(cancel)?;
        let abs = std::path::absolute(path)?;
        match &self.runner {
            Runner::InProcess => measure_pages(&abs),
            Runner::Child { exe } => worker::measure_djvu_in_child(exe, &abs, cancel),
        }
    }

    /// The names of a book's pages in the form the comic reader uses: `1.jpg`, `2.jpg`.
    pub fn page_names(&self, path: &Path, cancel: &Cancel) -> Result<Vec<String>> {
        Ok(page_list(self.pages(path, cancel)?))
    }

    /// Draws page `page` (counting from 0) once, as a JPEG in the cache, and returns its file.
    /// `key` names the book for the cache and must change when it does.
    pub fn page_file(&self, cache_root: &Path, key: &str, book: &Path, page: usize, cancel: &Cancel) -> Result<PathBuf> {
        let dir = comic_dir(cache_root, key);
        let out = dir.join(format!("{page:05}.jpg"));
        let present = |p: &Path| fs::metadata(p).is_ok_and(|m| m.len() > 0);
        if present(&out) {
            return Ok(out);
        }
        fs::create_dir_all(&dir)?;
        let _turn = self.turns.take(cancel)?;
        if present(&out) {
            return Ok(out); // someone else was asking for the same page
        }
        let part = dir.join(format!("{page:05}.jpg.part"));
        let result = (|| -> Result<()> {
            let abs = std::path::absolute(book)?;
            match &self.runner {
                Runner::InProcess => draw_page(&abs, page, &part)?,
                Runner::Child { exe } => worker::draw_djvu_in_child(exe, &abs, page, &std::path::absolute(&part)?, cancel)?,
            }
            fs::rename(&part, &out)?;
            Ok(())
        })();
        let _ = fs::remove_file(&part);
        result?;
        trim_cache(&cache_root.join("comics"), "", MAX_COMIC_CACHE);
        Ok(out)
    }
}

fn page_list(n: usize) -> Vec<String> {
    (1..=n).map(|i| format!("{i}.jpg")).collect()
}
