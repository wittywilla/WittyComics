// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

use crate::archive::{Listing, Want, Written, list_path, unpack_path};
use crate::cache::{comic_dir, trim_cache};
use crate::error::{Error, Result};
use crate::names::ext_of;
use crate::picture::Page;
use crate::proc::Cancel;
use crate::{MAX_COMIC_CACHE, MAX_PAGE_ANSWER, MAX_UNPACK_PAGE, READ_AHEAD, UNPACK_TIMEOUT, page_names, worker};
use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::{Condvar, LazyLock, Mutex};
use std::time::{Duration, Instant};

/// Where hostile archives are decoded.
#[derive(Debug, Clone)]
pub enum Runner {
    /// In this process: a crafted archive can bring it down. For tests, and for callers that
    /// are themselves short-lived.
    InProcess,
    /// In a child started from this program (see [`worker`]), with time and memory bounds.
    Child {
        /// The program to start: the module's own executable, which calls [`worker::run`] when
        /// it is started with the worker argument.
        exe: PathBuf,
    },
}

impl Runner {
    /// Lists an archive's headers. `budget` is as for [`list_path`].
    pub fn list(&self, path: &Path, budget: u64, cancel: &Cancel) -> Result<Listing> {
        match self {
            Runner::InProcess => {
                if cancel.is_cancelled() {
                    return Err(Error::Cancelled);
                }
                list_path(path, budget)
            }
            Runner::Child { exe } => worker::list_in_child(exe, path, budget, cancel),
        }
    }

    /// Unpacks files into a folder. See [`unpack_path`].
    pub fn unpack(&self, path: &Path, dst: &Path, want: &[Want], limit: u64, timeout: Duration, cancel: &Cancel) -> Result<Vec<Written>> {
        match self {
            Runner::InProcess => {
                if cancel.is_cancelled() {
                    return Err(Error::Cancelled);
                }
                unpack_path(path, dst, want, limit)
            }
            Runner::Child { exe } => worker::unpack_in_child(exe, path, dst, want, limit, timeout, cancel),
        }
    }
}

/// Each unpack costs a process and a disk, so only this many go at once, and one for each book.
const UNPACKS: usize = 2;
/// The longest a page waits for its turn.
const PATIENCE: Duration = Duration::from_secs(90);
/// The room the disk keeps: nothing is unpacked into less.
const ROOM: u64 = 512 << 20;

/// The books being unpacked now.
#[derive(Default)]
struct Turns {
    busy: Mutex<Vec<PathBuf>>,
    freed: Condvar,
}

static TURNS: LazyLock<Turns> = LazyLock::new(Turns::default);

struct Turn<'a>(&'a Turns, PathBuf);

impl Turns {
    /// Waits until the book isn't being unpacked and there is a place.
    fn take(&self, book: &Path, cancel: &Cancel, patience: Duration) -> Result<Turn<'_>> {
        let began = Instant::now();
        let mut busy = self.busy.lock().unwrap_or_else(|e| e.into_inner());
        loop {
            if cancel.is_cancelled() {
                return Err(Error::Cancelled);
            }
            if busy.len() < UNPACKS && !busy.iter().any(|b| b == book) {
                busy.push(book.to_path_buf());
                return Ok(Turn(self, book.to_path_buf()));
            }
            if began.elapsed() >= patience {
                return Err(Error::TimedOut);
            }
            busy = self.freed.wait_timeout(busy, Duration::from_millis(50)).unwrap_or_else(|e| e.into_inner()).0;
        }
    }
}

impl Drop for Turn<'_> {
    fn drop(&mut self) {
        self.0.busy.lock().unwrap_or_else(|e| e.into_inner()).retain(|b| b != &self.1);
        self.0.freed.notify_all();
    }
}

/// A comic in RAR, 7-Zip, TAR or a compressed file: a file on disk (the caller spools it there
/// first if it came over the network, see [`spool`](crate::spool)), unpacked a few pages at a
/// time into the cache.
#[derive(Debug, Clone)]
pub struct UnpackedComic {
    archive: PathBuf,
    cache_root: PathBuf,
    key: String,
    runner: Runner,
    pages: Vec<String>,
}

impl UnpackedComic {
    /// Reads the headers and lists the pages in reading order. `key` names the book for the
    /// cache and must change when the book does.
    pub fn open(archive: &Path, key: &str, cache_root: &Path, runner: Runner, cancel: &Cancel) -> Result<Self> {
        let listing = runner.list(archive, 0, cancel)?;
        let pages = page_names(listing.names());
        Ok(UnpackedComic { archive: archive.to_path_buf(), cache_root: cache_root.to_path_buf(), key: key.to_string(), runner, pages })
    }

    /// The pages' names, in reading order.
    pub fn pages(&self) -> &[String] {
        &self.pages
    }

    fn out_name(&self, i: usize) -> String {
        format!("{i:05}{}", ext_of(&self.pages[i]).to_lowercase())
    }

    /// Puts page `n` (counting from 0) in the cache and returns its file. A few pages after it
    /// come out too, and the cache is trimmed to [`MAX_COMIC_CACHE`].
    pub fn page_file(&self, n: usize, cancel: &Cancel) -> Result<PathBuf> {
        if n >= self.pages.len() {
            return Err(Error::NoSuchPage);
        }
        let dir = comic_dir(&self.cache_root, &self.key);
        let out = dir.join(self.out_name(n));
        let present = |p: &Path| fs::metadata(p).is_ok_and(|m| m.len() > 0);
        if present(&out) {
            return Ok(out);
        }
        let _turn = TURNS.take(&dir, cancel, PATIENCE)?;
        if present(&out) {
            return Ok(out);
        }
        fs::create_dir_all(&dir)?;
        if fs4::available_space(&dir).map_err(|_| Error::NoSpace)? < ROOM {
            return Err(Error::NoSpace);
        }
        let mut want = Vec::new();
        for i in n..self.pages.len().min(n + READ_AHEAD) {
            let name = self.out_name(i);
            if !dir.join(&name).exists() {
                want.push(Want { name: self.pages[i].clone(), out: name });
            }
        }
        let limit = want.len() as u64 * MAX_UNPACK_PAGE;
        self.runner.unpack(&self.archive, &dir, &want, limit, UNPACK_TIMEOUT, cancel)?;
        trim_cache(&self.cache_root.join("comics"), "", MAX_COMIC_CACHE);
        Ok(out)
    }

    /// Page `n` (counting from 0), as [`ZipComic::read_page`](crate::ZipComic::read_page) answers.
    pub fn page(&self, n: usize, cancel: &Cancel) -> Result<Page> {
        unpacked_page_bytes(&self.page_file(n, cancel)?)
    }
}

/// Reads a page out of the cache: refused above [`MAX_PAGE_ANSWER`], and checked to be a picture
/// that is shown as it is.
pub fn unpacked_page_bytes(path: &Path) -> Result<Page> {
    let f = fs::File::open(path)?;
    if f.metadata()?.len() > MAX_PAGE_ANSWER {
        return Err(Error::PageTooBig);
    }
    let mut bytes = Vec::new();
    f.take(MAX_PAGE_ANSWER + 1).read_to_end(&mut bytes)?;
    Page::new(bytes)
}

#[cfg(test)]
mod turn_tests {
    use super::*;

    #[test]
    fn one_book_at_a_time_and_others_go_on() {
        let (turns, cancel, soon) = (Turns::default(), Cancel::new(), Duration::from_millis(60));
        let first = turns.take(Path::new("a"), &cancel, soon).unwrap();
        assert_eq!(turns.take(Path::new("a"), &cancel, soon).err(), Some(Error::TimedOut));
        let _other = turns.take(Path::new("b"), &cancel, soon).unwrap();
        assert_eq!(turns.take(Path::new("c"), &cancel, soon).err(), Some(Error::TimedOut), "as many as may");
        drop(first);
        assert!(turns.take(Path::new("c"), &cancel, soon).is_ok());
    }
}
