// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! DjVu books, through DjVuLibre when it is installed.
//!
//! `djvused` counts a book's pages and `ddjvu` draws one at a time. Both are programs of their
//! own, so a hostile file costs a moment and a crash costs nothing. The caller says where they
//! are (the module gets that from the host's list of tools; [`ToolLookup`] keeps a search of
//! `PATH` for callers with no list). Drawing is limited to [`DRAWS_AT_ONCE`] programs at a
//! time, for everyone who can open the book.
//!
//! `ddjvu` prints a PNM picture, which is encoded as a JPEG here with a pure-Rust encoder: the
//! server this was ported from asked `ddjvu` for TIFF and had FFmpeg make the JPEG.

use crate::DRAWS_AT_ONCE;
use crate::cache::{comic_dir, trim_cache};
use crate::error::{Error, Result};
use crate::names::ListCache;
use crate::proc::{Cancel, run_bounded};
use crate::{MAX_COMIC_CACHE, MAX_COMIC_PAGES};
use std::collections::HashMap;
use std::ffi::OsStr;
use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::{Condvar, Mutex};
use std::time::{Duration, Instant, SystemTime};

/// How long counting a book's pages may take.
pub const COUNT_TIMEOUT: Duration = Duration::from_secs(30);
/// How long drawing one page may take.
pub const DRAW_TIMEOUT: Duration = Duration::from_secs(2 * 60);
/// The size a page is drawn to fit in, as `ddjvu` is asked for it.
pub const DRAW_SIZE: &str = "2000x2800";
/// The largest picture `ddjvu` may print before it is refused: [`DRAW_SIZE`] in colour is 17 MB.
pub const MAX_DRAWN: u64 = 64 << 20;
/// The quality pages are encoded at, from 1 to 100.
pub const JPEG_QUALITY: u8 = 90;
/// How long a tool search is kept before it is made again, so DjVuLibre being installed is
/// noticed.
pub const LOOK_AGAIN: Duration = Duration::from_secs(60);

type Search = Box<dyn Fn(&str) -> Option<PathBuf> + Send + Sync>;
type Found = HashMap<String, (Option<PathBuf>, Instant)>;

/// Finds programs on `PATH` and keeps what it found for [`LOOK_AGAIN`]: looking means trying
/// every folder (and on Windows every extension), which costs from 50 ms to seconds on a busy
/// machine. Nothing is looked for in the folder the program runs from.
pub struct ToolLookup {
    found: Mutex<Found>,
    search: Search,
}

impl Default for ToolLookup {
    fn default() -> Self {
        Self::new()
    }
}

impl ToolLookup {
    /// A lookup that searches the `PATH` of this process.
    pub fn new() -> Self {
        Self::with_search(|name| search_in(name, std::env::var_os("PATH").as_deref()))
    }

    /// A lookup with its own way of searching.
    pub fn with_search(search: impl Fn(&str) -> Option<PathBuf> + Send + Sync + 'static) -> Self {
        ToolLookup { found: Mutex::new(HashMap::new()), search: Box::new(search) }
    }

    /// The program called `name`, if it is installed.
    pub fn find(&self, name: &str) -> Option<PathBuf> {
        self.find_at(name, Instant::now())
    }

    /// [`find`](Self::find) with the time given, for tests.
    pub fn find_at(&self, name: &str, now: Instant) -> Option<PathBuf> {
        // Held while looking: the others asking want the same answer.
        let mut found = self.found.lock().unwrap_or_else(|e| e.into_inner());
        if let Some((p, at)) = found.get(name)
            && now.saturating_duration_since(*at) < LOOK_AGAIN
        {
            return p.clone();
        }
        let p = (self.search)(name).filter(|p| p.is_absolute());
        found.insert(name.to_string(), (p.clone(), now));
        p
    }

    /// Says DjVu pages can be drawn on this machine.
    pub fn has_djvu(&self) -> bool {
        self.find("ddjvu").is_some()
    }

    /// Plants an answer, for tests.
    pub fn remember(&self, name: &str, path: Option<PathBuf>, at: Instant) {
        self.found.lock().unwrap_or_else(|e| e.into_inner()).insert(name.to_string(), (path, at));
    }
}

/// Looks for a program in the folders of a `PATH` value.
pub fn search_in(name: &str, path_var: Option<&OsStr>) -> Option<PathBuf> {
    let dirs = std::env::split_paths(path_var?);
    let exts: Vec<String> = if cfg!(windows) {
        let e = std::env::var("PATHEXT").unwrap_or_else(|_| ".EXE;.CMD;.BAT".into());
        e.split(';').filter(|s| !s.is_empty()).map(str::to_string).collect()
    } else {
        vec![String::new()]
    };
    for dir in dirs {
        if !dir.is_absolute() {
            continue;
        }
        for ext in &exts {
            let p = dir.join(format!("{name}{ext}"));
            if is_program(&p) {
                return Some(p);
            }
        }
    }
    None
}

fn is_program(p: &Path) -> bool {
    let Ok(m) = fs::metadata(p) else { return false };
    if !m.is_file() {
        return false;
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        m.permissions().mode() & 0o111 != 0
    }
    #[cfg(not(unix))]
    {
        true
    }
}

/// The programs of DjVuLibre this crate uses, as the caller found them.
#[derive(Debug, Clone, Default)]
pub struct DjvuTools {
    /// `ddjvu`, which draws a page.
    pub ddjvu: Option<PathBuf>,
    /// `djvused`, which counts the pages.
    pub djvused: Option<PathBuf>,
}

impl DjvuTools {
    /// Looks both up.
    pub fn from_lookup(l: &ToolLookup) -> Self {
        DjvuTools { ddjvu: l.find("ddjvu"), djvused: l.find("djvused") }
    }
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
/// bounds the programs running at once.
pub struct Djvu {
    tools: DjvuTools,
    turns: Turns,
    lists: ListCache,
}

/// Counts pages from the file's own directory, without any program.
pub fn pages_from_header(path: &Path) -> usize {
    let Ok(mut f) = fs::File::open(path) else { return 0 };
    let mut h = [0u8; 48];
    let mut n = 0;
    while n < h.len() {
        match f.read(&mut h[n..]) {
            Ok(0) | Err(_) => break,
            Ok(k) => n += k,
        }
    }
    if n < 16 || &h[..8] != b"AT&TFORM" {
        return 0;
    }
    match &h[12..16] {
        b"DJVU" => 1,
        // DIRM: flags, then a two-byte count of the components (pages and shared parts).
        b"DJVM" if n >= 16 + 11 && &h[16..20] == b"DIRM" => (usize::from(h[25]) << 8) | usize::from(h[26]),
        _ => 0,
    }
}

impl Djvu {
    /// A reader that uses these programs.
    pub fn new(tools: DjvuTools) -> Self {
        Self::with_draws_at_once(tools, DRAWS_AT_ONCE)
    }

    /// A reader with its own bound on programs at once.
    pub fn with_draws_at_once(tools: DjvuTools, n: usize) -> Self {
        Djvu { tools, turns: Turns { free: Mutex::new(n.max(1)), cv: Condvar::new() }, lists: ListCache::new() }
    }

    /// Says pages can be drawn.
    pub fn can_draw(&self) -> bool {
        self.tools.ddjvu.is_some()
    }

    /// How many pages a book has: `djvused` says, and if it isn't there or fails, the file's own
    /// directory does. The answer is kept for as long as the file keeps its modification time,
    /// since a reader asks with each page turned.
    pub fn pages(&self, path: &Path, cancel: &Cancel) -> usize {
        let mtime = fs::metadata(path).and_then(|m| m.modified()).ok();
        let key = path.to_string_lossy();
        if let Some(t) = mtime
            && let Some(p) = self.lists.get(&key, t)
        {
            return p.len();
        }
        let mut n = 0usize;
        if let Some(tool) = &self.tools.djvused
            && let Ok(_turn) = self.turns.take(cancel)
            && let Ok(abs) = std::path::absolute(path)
        {
            let mut cmd = Command::new(tool);
            cmd.arg("-e").arg("n").arg(&abs); // an absolute path can't read as an option
            if let Ok(done) = run_bounded(cmd, None, COUNT_TIMEOUT, cancel)
                && done.status.success()
            {
                n = String::from_utf8_lossy(&done.stdout).trim().parse().unwrap_or(0);
            }
        }
        if n == 0 {
            n = pages_from_header(path);
        }
        let n = n.min(MAX_COMIC_PAGES);
        if let Some(t) = mtime {
            self.lists.put(&key, t, page_list(n));
        }
        n
    }

    /// The names of a book's pages in the form the comic reader uses: `1.jpg`, `2.jpg`.
    pub fn page_names(&self, path: &Path, cancel: &Cancel) -> Vec<String> {
        page_list(self.pages(path, cancel))
    }

    /// Draws page `page` (counting from 0) once, as a JPEG in the cache, and returns its file.
    /// It has a time limit, so a hostile file costs a moment; `ddjvu` is a separate program, so a
    /// crash costs nothing. `key` names the book for the cache and must change when it does.
    pub fn page_file(&self, cache_root: &Path, key: &str, book: &Path, page: usize, cancel: &Cancel) -> Result<PathBuf> {
        let Some(tool) = &self.tools.ddjvu else { return Err(Error::NeedsDjVu) };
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
        let tmp = dir.join(format!("{page:05}.tmp.pnm"));
        let part = dir.join(format!("{page:05}.jpg.part"));
        let result = (|| -> Result<()> {
            let abs = std::path::absolute(book)?; // so no name can read as an option
            let mut cmd = Command::new(tool);
            cmd.arg("-format=pnm").arg(format!("-page={}", page + 1)).arg(format!("-size={DRAW_SIZE}")).arg(&abs).arg(&tmp);
            let done = run_bounded(cmd, None, DRAW_TIMEOUT, cancel)?;
            if !done.status.success() {
                return Err(Error::Damaged);
            }
            if fs::metadata(&tmp)?.len() > MAX_DRAWN {
                return Err(Error::TooBig);
            }
            let jpeg = pnm_to_jpeg(&fs::read(&tmp)?)?;
            fs::write(&part, jpeg)?;
            fs::rename(&part, &out)?;
            Ok(())
        })();
        let _ = fs::remove_file(&tmp);
        let _ = fs::remove_file(&part);
        result?;
        trim_cache(&cache_root.join("comics"), "", MAX_COMIC_CACHE);
        Ok(out)
    }
}

fn page_list(n: usize) -> Vec<String> {
    (1..=n).map(|i| format!("{i}.jpg")).collect()
}

/// Reads the digits of a PNM header, skipping blanks and comments.
fn pnm_number(b: &[u8], at: &mut usize) -> Option<usize> {
    loop {
        while *at < b.len() && b[*at].is_ascii_whitespace() {
            *at += 1;
        }
        if b.get(*at) == Some(&b'#') {
            while *at < b.len() && b[*at] != b'\n' {
                *at += 1;
            }
        } else {
            break;
        }
    }
    let start = *at;
    while *at < b.len() && b[*at].is_ascii_digit() {
        *at += 1;
    }
    std::str::from_utf8(&b[start..*at]).ok()?.parse().ok()
}

/// Turns what `ddjvu` prints (PBM, PGM or PPM, 8 bits) into a JPEG.
pub fn pnm_to_jpeg(b: &[u8]) -> Result<Vec<u8>> {
    use jpeg_encoder::{ColorType, Encoder};
    let magic = b.get(..2).ok_or(Error::Damaged)?;
    let mut at = 2;
    let width = pnm_number(b, &mut at).ok_or(Error::Damaged)?;
    let height = pnm_number(b, &mut at).ok_or(Error::Damaged)?;
    let bilevel = magic == b"P4";
    if !matches!(magic, b"P4" | b"P5" | b"P6") || width == 0 || height == 0 || width > 65_535 || height > 65_535 {
        return Err(Error::Damaged);
    }
    if !bilevel {
        let max = pnm_number(b, &mut at).ok_or(Error::Damaged)?;
        if max == 0 || max > 255 {
            return Err(Error::Damaged);
        }
    }
    at += 1; // the one blank after the header
    let data = b.get(at..).ok_or(Error::Damaged)?;
    let (pixels, color) = match magic {
        b"P4" => {
            let row = width.div_ceil(8);
            if data.len() < row * height {
                return Err(Error::Damaged);
            }
            let mut px = Vec::with_capacity(width * height);
            for y in 0..height {
                for x in 0..width {
                    let bit = (data[y * row + x / 8] >> (7 - x % 8)) & 1;
                    px.push(if bit == 1 { 0 } else { 255 }); // 1 is black
                }
            }
            (px, ColorType::Luma)
        }
        b"P5" => (data.get(..width * height).ok_or(Error::Damaged)?.to_vec(), ColorType::Luma),
        _ => (data.get(..width * height * 3).ok_or(Error::Damaged)?.to_vec(), ColorType::Rgb),
    };
    let mut out = Vec::new();
    let enc = Encoder::new(&mut out, JPEG_QUALITY);
    enc.encode(&pixels, width as u16, height as u16, color).map_err(|_| Error::Damaged)?;
    Ok(out)
}

/// When a file was last changed, for a cache key.
pub fn modified(path: &Path) -> Option<SystemTime> {
    fs::metadata(path).and_then(|m| m.modified()).ok()
}
