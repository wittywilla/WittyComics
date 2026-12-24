// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Reading a comic of the library: what it is, how many pages it has, one page as a picture.
//!
//! - ZIP is read in place, through ranged reads of the host ([`Remote`]), a directory and then one
//!   entry; nothing is kept between calls, since the host's token for a call doesn't outlive it.
//! - RAR, 7-Zip, TAR and compressed files are copied (spooled) into the module's cache folder in
//!   reads of at most 4 MiB, then opened by the comic crate: its child process (this program, started
//!   with the worker argument) lists and unpacks them a few pages at a time.
//! - DjVu is spooled the same way and drawn by the comic crate, also in its child, one `Djvu` for the whole process.
//!
//! A comic's cache key is its item, the sizes and names of its files and a hash of the first and last
//! 64 KiB of the main one: the host's file list gives no modified time.

use crate::comicinfo::{self, ComicInfo};
use crate::model::Fail;
use crate::ranges::{FileRef, Hosting, Remote};
use sha1::{Digest, Sha1};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use witty_comic::djvu::Djvu;
pub use witty_comic::formats::{EXTENSIONS, FORMATS, is_comic_name};
use witty_comic::{Cancel, Error as ComicError, Kind, Page, Runner, UnpackedComic, ZipComic, picture_size};

/// The width and height of each page of a comic.
pub type Sizes = Arc<Vec<(u32, u32)>>;

/// How long opening a comic may spend measuring its pages.
const SIZING: Duration = Duration::from_secs(20);

/// How long what was learned about an item (its kind and key) is kept: the reader asks with every
/// page, and the file is read again for its key after this.
const OPENED_KEPT: Duration = Duration::from_secs(60);
/// How many items are remembered.
const OPENED_MAX: usize = 64;
/// How many unpacked comics' page lists are remembered.
const UNPACKED_MAX: usize = 64;
/// The most a comic that must be spooled may be: more is [`ComicError::TooBig`].
pub const MAX_SPOOL: u64 = 8 << 30;
/// How much spooled comics the cache keeps; the oldest go first and are copied again when wanted.
pub const MAX_SPOOLED: u64 = 8 << 30;
/// The largest comic a scan spools for its ComicInfo.xml and cover: the scan's own budget.
pub const SCAN_SPOOL_MAX: u64 = 512 << 20;
/// How much of the start and end of a file its key hashes.
const KEY_BYTES: u64 = 64 << 10;
/// The poster the module sets is at most this many bytes (the host takes 2 MB).
pub const POSTER_MAX: usize = 2_000_000;
/// The size a poster is made to fit (never larger than its page).
pub const POSTER_WIDTH: u32 = 600;
/// See [`POSTER_WIDTH`].
pub const POSTER_HEIGHT: u32 = 900;

/// What was learned about an item.
#[derive(Debug)]
pub struct Opened {
    /// What names it in the cache.
    pub key: String,
    /// What its bytes are.
    pub kind: Kind,
    /// Its files.
    pub files: Vec<FileRef>,
    /// Which of them is the comic (a split RAR's later parts are not).
    pub main: usize,
}

impl Opened {
    /// The comic's own file.
    pub fn file(&self) -> &FileRef {
        &self.files[self.main]
    }

    /// The size of all its files: what a copy of it takes.
    pub fn size(&self) -> u64 {
        self.files.iter().map(|f| f.size).sum()
    }
}

/// Reads comics for the whole process.
pub struct Comics {
    root: Option<PathBuf>,
    runner: Runner,
    opened: Mutex<HashMap<String, (Instant, Arc<Opened>)>>,
    unpacked: Mutex<HashMap<String, UnpackedComic>>,
    sizes: Mutex<HashMap<String, Sizes>>,
    djvu: Arc<Djvu>,
    /// One copy to the cache at a time: it is the disk's turn, and what is there is checked again
    /// once it comes.
    spooling: tokio::sync::Mutex<()>,
}

/// Cancels the work of a call whose answer nobody waits for any more.
struct Abandoned(Cancel);

impl Drop for Abandoned {
    fn drop(&mut self) {
        self.0.cancel();
    }
}

async fn blocking<T: Send + 'static>(f: impl FnOnce() -> Result<T, ComicError> + Send + 'static) -> Result<T, Fail> {
    tokio::task::spawn_blocking(f).await.map_err(Fail::failed)?.map_err(Fail::from_comic)
}

fn lock<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}

/// A file name that can be a file of the cache: its last part, with what a file system may not have
/// (or a program may take for an option) made `_`.
pub fn safe_name(name: &str) -> String {
    let last = name.rsplit(['/', '\\']).next().unwrap_or(name);
    let mut s: String = last.chars().map(|c| if c.is_control() || "<>:\"|?*".contains(c) { '_' } else { c }).collect();
    if s.is_empty() || s == "." || s == ".." || s.starts_with('-') {
        s.insert(0, '_');
    }
    let long = s.chars().count();
    if long <= 120 {
        return s;
    }
    // The ending stays: it says what the file is, and which part of a split archive.
    s.chars().take(104).chain(s.chars().skip(long - 16)).collect()
}

impl Comics {
    /// Reads comics with the cache in `root` (none: only ZIP comics can be read) and archives
    /// decoded by `runner`.
    pub fn new(root: Option<PathBuf>, runner: Runner) -> Self {
        if let Runner::Child { exe } = &runner {
            witty_comic::convert::use_worker(exe.clone());
        }
        let djvu = Arc::new(Djvu::new(runner.clone()));
        Comics {
            root,
            runner,
            opened: Mutex::default(),
            unpacked: Mutex::default(),
            sizes: Mutex::default(),
            djvu,
            spooling: tokio::sync::Mutex::new(()),
        }
    }

    fn root(&self) -> Result<&Path, Fail> {
        self.root.as_deref().ok_or_else(|| Fail::new(503, "COMICS503", "WittyComics has no folder to keep what it unpacks in"))
    }

    /// Looks at an item: its files (the server says if the person may see it), what the comic is,
    /// and its key. What is learned is kept for a minute for as long as the files keep their sizes.
    pub async fn open(&self, host: &Arc<dyn Hosting>, item: &str) -> Result<Arc<Opened>, Fail> {
        let files = host.files(item).await?;
        let main = files.iter().position(|f| !witty_comic::is_later_volume(&safe_name(&f.name))).ok_or_else(|| match files.is_empty() {
            true => Fail::new(404, "COMICS404", "this item has no comic file"),
            false => Fail::from_comic(ComicError::MissingPart),
        })?;
        let sizes = |fs: &[FileRef]| fs.iter().map(|f| (f.index, f.size)).collect::<Vec<_>>();
        if let Some((at, o)) = lock(&self.opened).get(item)
            && at.elapsed() < OPENED_KEPT
            && sizes(&o.files) == sizes(&files)
        {
            return Ok(o.clone());
        }
        let f = &files[main];
        let head = host.read(item, f.index, 0, f.size.min(KEY_BYTES)).await?;
        let tail = if f.size > KEY_BYTES { host.read(item, f.index, f.size - KEY_BYTES, KEY_BYTES).await? } else { Vec::new() };
        let mut h = Sha1::new();
        h.update(item.as_bytes());
        for f in &files {
            h.update(format!("\n{}\t{}\t{}", f.index, f.size, f.name).as_bytes());
        }
        h.update(&head);
        h.update(&tail);
        let key: String = h.finalize().iter().map(|b| format!("{b:02x}")).collect();
        let kind = witty_comic::sniff(&head, &f.name);
        let o = Arc::new(Opened { key, kind, files, main });
        let mut opened = lock(&self.opened);
        if opened.len() >= OPENED_MAX {
            opened.clear();
        }
        opened.insert(item.to_string(), (Instant::now(), o.clone()));
        Ok(o)
    }

    /// Copies the comic's files into the cache (those not there yet) and answers where the comic
    /// itself is. Each is read in ranges of at most 4 MiB.
    async fn spooled(&self, host: &Arc<dyn Hosting>, item: &str, o: &Opened, most: u64) -> Result<PathBuf, Fail> {
        let root = self.root()?;
        let dir = root.join("spool").join(&o.key);
        if o.files.len() > witty_comic::MAX_VOLUMES as usize {
            return Err(Fail::from_comic(ComicError::TooMany));
        }
        let total: u64 = o.files.iter().map(|f| f.size).sum();
        if total > most {
            return Err(Fail::from_comic(ComicError::TooBig));
        }
        let wanted: Vec<(PathBuf, FileRef)> = o.files.iter().map(|f| (dir.join(safe_name(&f.name)), f.clone())).collect();
        let whole = |w: &[(PathBuf, FileRef)]| w.iter().all(|(p, f)| std::fs::metadata(p).is_ok_and(|m| m.len() == f.size));
        if !whole(&wanted) {
            let _turn = self.spooling.lock().await;
            if !whole(&wanted) {
                let tmp = wanted.clone();
                let host = host.clone();
                let item = item.to_string();
                let dir2 = dir.clone();
                blocking(move || {
                    std::fs::create_dir_all(&dir2)?;
                    for (path, f) in tmp {
                        if std::fs::metadata(&path).is_ok_and(|m| m.len() == f.size) {
                            continue;
                        }
                        witty_comic::spool(&Remote::new(host.clone(), &item, &f), &path, MAX_SPOOL)?;
                    }
                    Ok(())
                })
                .await?;
                let spool_dir = root.join("spool");
                let _ = tokio::task::spawn_blocking(move || witty_comic::trim_cache(&spool_dir, "", MAX_SPOOLED)).await;
            }
        }
        Ok(wanted[o.main.min(wanted.len() - 1)].0.clone())
    }

    async fn unpacked_comic(&self, host: &Arc<dyn Hosting>, item: &str, o: &Opened, cancel: &Cancel) -> Result<UnpackedComic, Fail> {
        let path = self.spooled(host, item, o, MAX_SPOOL).await?;
        if let Some(u) = lock(&self.unpacked).get(&o.key) {
            return Ok(u.clone());
        }
        let (root, key, runner, cancel) = (self.root()?.to_path_buf(), o.key.clone(), self.runner.clone(), cancel.clone());
        let u = blocking(move || UnpackedComic::open(&path, &key, &root, runner, &cancel)).await?;
        let mut m = lock(&self.unpacked);
        if m.len() >= UNPACKED_MAX {
            m.clear();
        }
        m.insert(o.key.clone(), u.clone());
        Ok(u)
    }

    /// How many pages the comic has.
    pub async fn info(&self, host: &Arc<dyn Hosting>, item: &str) -> Result<usize, Fail> {
        let o = self.open(host, item).await?;
        let cancel = Cancel::new();
        let _abandoned = Abandoned(cancel.clone());
        match o.kind {
            Kind::Zip => {
                let remote = Remote::new(host.clone(), item, o.file());
                blocking(move || Ok(ZipComic::open(remote)?.pages().len())).await
            }
            Kind::Djvu => {
                let djvu = self.djvu.clone();
                let path = self.spooled(host, item, &o, MAX_SPOOL).await?;
                blocking(move || djvu.pages(&path, &cancel)).await
            }
            Kind::Unknown => Err(Fail::from_comic(ComicError::Damaged)),
            _ => Ok(self.unpacked_comic(host, item, &o, &cancel).await?.pages().len()),
        }
    }

    /// The width and height of every page, for handwriting on them. None: a page doesn't say, or finding
    /// out takes longer than a person waits for a book to open. What was found is kept.
    pub async fn sizes(&self, host: &Arc<dyn Hosting>, item: &str) -> Option<Sizes> {
        let o = self.open(host, item).await.ok()?;
        if let Some(s) = lock(&self.sizes).get(&o.key) {
            return Some(s.clone());
        }
        let cancel = Cancel::new();
        let _abandoned = Abandoned(cancel.clone());
        let until = Instant::now() + SIZING;
        let found: Result<Option<Vec<(u32, u32)>>, Fail> = match o.kind {
            Kind::Zip => {
                let remote = Remote::new(host.clone(), item, o.file());
                blocking(move || {
                    let mut zip = ZipComic::open(remote)?;
                    let mut all = Vec::new();
                    for n in 0..zip.pages().len() {
                        match zip.page_size(n)? {
                            Some(size) if Instant::now() < until => all.push(size),
                            _ => return Ok(None),
                        }
                    }
                    Ok(Some(all))
                })
                .await
            }
            Kind::Djvu => {
                let djvu = self.djvu.clone();
                let path = self.spooled(host, item, &o, MAX_SPOOL).await.ok()?;
                blocking(move || djvu.sizes(&path, &cancel).map(Some)).await
            }
            Kind::Unknown => return None,
            _ => {
                let comic = self.unpacked_comic(host, item, &o, &cancel).await.ok()?;
                blocking(move || {
                    let mut all = Vec::new();
                    for n in 0..comic.pages().len() {
                        match picture_size(&comic.page(n, &cancel)?.bytes) {
                            Some(size) if Instant::now() < until => all.push(size),
                            _ => return Ok(None),
                        }
                    }
                    Ok(Some(all))
                })
                .await
            }
        };
        let all: Sizes = Arc::new(found.ok()??);
        let mut kept = lock(&self.sizes);
        if kept.len() >= UNPACKED_MAX {
            kept.clear();
        }
        kept.insert(o.key.clone(), all.clone());
        Some(all)
    }

    /// Page `n` (counting from 0) as a picture and its content type.
    pub async fn page(&self, host: &Arc<dyn Hosting>, item: &str, n: usize) -> Result<Page, Fail> {
        let o = self.open(host, item).await?;
        self.page_of(host, item, &o, n).await
    }

    async fn page_of(&self, host: &Arc<dyn Hosting>, item: &str, o: &Opened, n: usize) -> Result<Page, Fail> {
        let cancel = Cancel::new();
        let _abandoned = Abandoned(cancel.clone());
        match o.kind {
            Kind::Zip => {
                let remote = Remote::new(host.clone(), item, o.file());
                blocking(move || ZipComic::open(remote)?.read_page(n)).await
            }
            Kind::Djvu => {
                let djvu = self.djvu.clone();
                let path = self.spooled(host, item, o, MAX_SPOOL).await?;
                let (root, key) = (self.root()?.to_path_buf(), o.key.clone());
                blocking(move || {
                    if n >= djvu.pages(&path, &cancel)? {
                        return Err(ComicError::NoSuchPage);
                    }
                    witty_comic::unpacked_page_bytes(&djvu.page_file(&root, &key, &path, n, &cancel)?)
                })
                .await
            }
            Kind::Unknown => Err(Fail::from_comic(ComicError::Damaged)),
            _ => {
                let u = self.unpacked_comic(host, item, o, &cancel).await?;
                blocking(move || u.page(n, &cancel)).await
            }
        }
    }

    /// What the comic's ComicInfo.xml says, read for a scan: from a ZIP in place, from other
    /// archives when they are no larger than [`SCAN_SPOOL_MAX`] (they are copied and a child
    /// takes the one file out). `None` when it has none, or can't be read that cheaply.
    pub async fn comic_info(&self, host: &Arc<dyn Hosting>, item: &str) -> Result<Option<ComicInfo>, Fail> {
        let o = self.open(host, item).await?;
        let cancel = Cancel::new();
        let _abandoned = Abandoned(cancel.clone());
        let is_info = |n: &str| n.to_ascii_lowercase().rsplit('/').next() == Some("comicinfo.xml");
        let bytes = match o.kind {
            Kind::Zip => {
                let remote = Remote::new(host.clone(), item, o.file());
                blocking(move || ZipComic::open(remote)?.read_named(is_info, comicinfo::MAX_BYTES)).await?
            }
            Kind::Djvu | Kind::Unknown => None,
            _ if o.size() > SCAN_SPOOL_MAX || self.root.is_none() => None,
            _ => {
                let path = self.spooled(host, item, &o, SCAN_SPOOL_MAX).await?;
                let (root, key, runner) = (self.root()?.to_path_buf(), o.key.clone(), self.runner.clone());
                blocking(move || witty_comic::info_in_archive(&runner, &path, &root, &key, &cancel)).await?
            }
        };
        Ok(bytes.map(|b| comicinfo::parse(&b)))
    }

    /// The picture to give the comic as its poster: the page ComicInfo.xml calls the cover, else the
    /// first. `None` when there is none, it is larger than [`POSTER_MAX`] (only a picture that can be decoded is made smaller), isn't a picture a browser shows, or the comic is too large to look into.
    pub async fn cover(&self, host: &Arc<dyn Hosting>, item: &str) -> Result<Option<(Page, String)>, Fail> {
        let o = self.open(host, item).await?;
        if !matches!(o.kind, Kind::Zip) && (o.size() > SCAN_SPOOL_MAX || self.root.is_none()) {
            return Ok(None);
        }
        let want = if matches!(o.kind, Kind::Zip) { self.comic_info(host, item).await?.and_then(|i| i.cover).unwrap_or(0) } else { 0 };
        // What can't be a poster is no poster; anything else is a failure.
        let tolerated = |f: Fail| if matches!(f.code, "picture" | "nopage" | "pagetoobig") { Ok(None) } else { Err(f) };
        let page = match self.page_of(host, item, &o, want).await {
            Ok(p) => p,
            Err(f) if want > 0 && f.code == "nopage" => match self.page_of(host, item, &o, 0).await {
                Ok(p) => p,
                Err(f) => return tolerated(f),
            },
            Err(f) => return tolerated(f),
        };
        // A poster is a small picture: made from the page, or the page itself when it can't be decoded and is small.
        let source = page.bytes.clone();
        let made = blocking(move || Ok(witty_comic::convert::poster_jpeg(&source, POSTER_WIDTH, POSTER_HEIGHT))).await?;
        if let Some(mut jpeg) = made {
            // A plain binding or a blank leaf says nothing: the next page with a drawing does, if there is one soon.
            if crate::whole::flat(&jpeg) {
                for n in want + 1..crate::whole::LEAVES {
                    let Ok(next) = self.page_of(host, item, &o, n).await else { break };
                    let drawn = blocking(move || Ok(witty_comic::convert::poster_jpeg(&next.bytes, POSTER_WIDTH, POSTER_HEIGHT))).await?;
                    if let Some(drawn) = drawn.filter(|d| !crate::whole::flat(d)) {
                        jpeg = drawn;
                        break;
                    }
                }
            }
            // Seen whole on a card, whatever the page's shape.
            let (content_type, bytes) = blocking(move || Ok(crate::whole::on_a_card(jpeg))).await?;
            return Ok(Some((Page { bytes, content_type }, o.key.clone())));
        }
        if page.bytes.len() > POSTER_MAX {
            return Ok(None);
        }
        Ok(Some((page, o.key.clone())))
    }
}
