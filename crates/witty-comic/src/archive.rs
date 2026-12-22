// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Reading archives by file name: listing what they hold and unpacking chosen files into a
//! folder. Everything here decodes hostile input; callers that can't afford a crash run it in
//! a child process ([`crate::worker`]).

use crate::error::{Error, Result};
use crate::kind::{Compression, Kind, SNIFF_LEN, sniff};
use crate::source::Cursor;
use crate::volumes::Joined;
use crate::zipcomic::check_zip_directory;
use crate::{MAX_DICTIONARY, MAX_ENTRIES, MAX_NAME_LEN, MAX_RATIO, MAX_UNPACKED, RATIO_FLOOR};
use std::collections::{HashMap, HashSet};
use std::fs::File;
use std::io::{self, BufReader, Read, Seek, SeekFrom, Write};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::{Component, Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

/// One regular file in an archive.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Entry {
    /// Its checked name: relative, with forward slashes.
    pub name: String,
    /// Its size, when the archive says.
    pub size: Option<u64>,
    /// Its CRC-32 as the archive records it, or 0.
    pub crc: u32,
}

/// What an archive holds, read from its headers. Partial: a `.tar.gz` has no index, so a scan
/// looks only so far into one.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Listing {
    /// The files, in archive order.
    pub entries: Vec<Entry>,
    /// Whether the archive goes on past what was read.
    pub partial: bool,
}

impl Listing {
    /// The names, for [`page_names`](crate::page_names).
    pub fn names(&self) -> impl Iterator<Item = &str> {
        self.entries.iter().map(|e| e.name.as_str())
    }

    /// Applies the rules again on this side of a pipe.
    pub(crate) fn check(&self) -> Result<()> {
        if self.entries.len() > MAX_ENTRIES {
            return Err(Error::TooMany);
        }
        for e in &self.entries {
            match clean_name(&e.name) {
                Ok(n) if n == e.name => {}
                _ => return Err(Error::Unsafe),
            }
        }
        Ok(())
    }
}

/// One file to unpack.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Want {
    /// Its name in the archive, as [`Listing`] gave it.
    pub name: String,
    /// Its name in the folder: relative, with no `..`.
    pub out: String,
}

/// One file that arrived.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Written {
    /// Its name in the folder.
    pub out: String,
    /// Its size.
    pub size: u64,
}

/// Checks a name from inside an archive and makes it a plain relative path with forward
/// slashes. Anything that climbs out, is absolute, names a drive or a device, or can't be a
/// file name here, is [`Error::Unsafe`].
pub fn clean_name(raw: &str) -> Result<String> {
    if raw.is_empty() || raw.len() > MAX_NAME_LEN {
        return Err(Error::Unsafe);
    }
    let n = raw.replace('\\', "/");
    let b = n.as_bytes();
    if n.starts_with('/') || (b.len() >= 2 && b[1] == b':') {
        return Err(Error::Unsafe);
    }
    let mut parts: Vec<&str> = Vec::new();
    for seg in n.split('/') {
        match seg {
            "" | "." => continue,
            ".." => return Err(Error::Unsafe),
            _ => {}
        }
        if seg.chars().any(|c| (c as u32) < 0x20 || c as u32 == 0x7f) {
            return Err(Error::Unsafe);
        }
        if cfg!(windows) && (seg.contains(['<', '>', ':', '"', '|', '?', '*']) || seg.ends_with('.') || seg.ends_with(' ') || reserved(seg))
        {
            return Err(Error::Unsafe);
        }
        parts.push(seg);
    }
    let out = parts.join("/");
    if out.is_empty() {
        return Err(Error::Unsafe);
    }
    Ok(out)
}

/// Device names that can't be file names on Windows.
fn reserved(seg: &str) -> bool {
    let stem = seg.split('.').next().unwrap_or(seg).to_ascii_uppercase();
    matches!(stem.as_str(), "CON" | "PRN" | "AUX" | "NUL")
        || ((stem.starts_with("COM") || stem.starts_with("LPT")) && stem.len() == 4 && stem.as_bytes()[3].is_ascii_digit())
}

/// What archivers and desktops leave behind: never part of what an archive holds.
fn clutter(name: &str) -> bool {
    name.to_lowercase()
        .split('/')
        .any(|seg| matches!(seg, "__macosx" | "@eadir" | ".ds_store" | "thumbs.db" | "desktop.ini") || seg.starts_with("._"))
}

/// Collects entries and keeps the rules in one place.
#[derive(Default)]
pub(crate) struct Lister {
    pub out: Listing,
    seen: HashSet<String>,
    pub total: u64,
}

impl Lister {
    pub fn add(&mut self, raw: &str, size: Option<u64>) -> Result<()> {
        self.add_crc(raw, size, 0)
    }

    pub fn add_crc(&mut self, raw: &str, size: Option<u64>, crc: u32) -> Result<()> {
        let n = clean_name(raw)?;
        if clutter(&n) {
            return Ok(());
        }
        if !self.seen.insert(n.to_lowercase()) {
            return Ok(()); // the same name twice, or differing only in case: the first stands
        }
        if self.out.entries.len() >= MAX_ENTRIES {
            return Err(Error::TooMany);
        }
        let s = size.unwrap_or(0);
        if s > MAX_UNPACKED {
            return Err(Error::TooBig);
        }
        self.total += s;
        if self.total > MAX_UNPACKED {
            return Err(Error::TooBig);
        }
        self.out.entries.push(Entry { name: n, size, crc });
        Ok(())
    }

    pub fn done(self, archive_len: u64) -> Result<Listing> {
        if self.total > RATIO_FLOOR && self.total / archive_len.max(1) > MAX_RATIO {
            return Err(Error::TooBig);
        }
        Ok(self.out)
    }
}

/// An error that went through a decoder's `io::Error` comes out as ours.
pub(crate) fn io_err(e: &io::Error) -> Error {
    if let Some(inner) = e.get_ref() {
        if let Some(ours) = inner.downcast_ref::<Error>() {
            return *ours;
        }
        if let Some(sz) = inner.downcast_ref::<sevenz_rust2::Error>() {
            return sevenz_err(sz);
        }
    }
    Error::from_io(e)
}

fn sevenz_err(e: &sevenz_rust2::Error) -> Error {
    use sevenz_rust2::Error as S;
    match e {
        S::PasswordRequired | S::MaybeBadPassword(_) => Error::Encrypted,
        S::UnsupportedCompressionMethod(m) if m.to_ascii_uppercase().contains("AES") => Error::Encrypted,
        S::UnsupportedCompressionMethod(_) | S::Unsupported(_) => Error::Method,
        S::MaxMemLimited { .. } | S::TotalSizeLimitExceeded { .. } => Error::TooBig,
        S::EntryLimitExceeded { .. } => Error::TooMany,
        S::Io(e, _) => io_err(e),
        S::FileOpen(..) | S::FileNotFound => Error::Unavailable,
        _ => Error::Damaged,
    }
}

fn rar_err(e: &rars::Error) -> Error {
    use rars::ErrorKind as K;
    if matches!(e.root_cause(), rars::Error::FeatureDisabled { .. } | rars::Error::NeedPassword) {
        return Error::Encrypted;
    }
    match e.kind() {
        K::PasswordRequired | K::BadPassword => Error::Encrypted,
        K::UnsupportedFormat | K::UnsupportedFeature => Error::Method,
        K::ResourceLimit => Error::TooBig,
        K::Cancelled => Error::Cancelled,
        K::UnsafePath => Error::Unsafe,
        _ => Error::Damaged,
    }
}

pub(crate) fn zip_err(e: &zip::result::ZipError) -> Error {
    use zip::result::ZipError as Z;
    match e {
        Z::Io(e) => io_err(e),
        Z::FileNotFound => Error::NoSuchPage,
        Z::InvalidPassword => Error::Encrypted,
        Z::UnsupportedArchive(m) if m.to_lowercase().contains("password") => Error::Encrypted,
        Z::UnsupportedArchive(_) | Z::CompressionMethodNotSupported(_) => Error::Method,
        _ => Error::Damaged,
    }
}

/// Runs what decodes an archive so that a panic is only an error.
fn guarded<T>(f: impl FnOnce() -> Result<T>) -> Result<T> {
    match catch_unwind(AssertUnwindSafe(f)) {
        Ok(r) => r,
        Err(_) => Err(Error::Damaged),
    }
}

fn head_of(p: &Path) -> Result<(File, Vec<u8>)> {
    let mut f = File::open(p)?;
    let mut b = vec![0u8; SNIFF_LEN];
    let mut got = 0;
    while got < b.len() {
        let n = f.read(&mut b[got..])?;
        if n == 0 {
            break;
        }
        got += n;
    }
    b.truncate(got);
    f.seek(SeekFrom::Start(0))?;
    Ok((f, b))
}

fn name_of(p: &Path) -> String {
    p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default()
}

/// Reads an archive's headers. `budget`, above zero, is how many bytes of a compressed tar to
/// read through before giving a partial answer.
pub fn list_path(p: &Path, budget: u64) -> Result<Listing> {
    guarded(|| {
        let (file, head) = head_of(p)?;
        let mut archive_len = file.metadata()?.len();
        let kind = sniff(&head, &name_of(p));
        let mut l = Lister::default();
        match kind {
            Kind::SevenZ => {
                let joined = Joined::open(p)?;
                archive_len = joined.len();
                list_7z(joined, &mut l)?;
            }
            Kind::Zip => list_zip(file, &mut l)?,
            Kind::Rar => list_rar(p, &mut l)?,
            Kind::Tar => list_tar(file, None, budget, &mut l)?,
            Kind::Single(how) => list_single(file, p, how, archive_len, &mut l)?,
            Kind::TarCompressed(how) => list_tar(file, Some(how), budget, &mut l)?,
            Kind::Djvu | Kind::Unknown => return Err(Error::Damaged),
        }
        l.done(archive_len)
    })
}

// ------------------------------------------------------------------------------- 7-Zip

const SEVENZ_MEMORY_KB: usize = (MAX_DICTIONARY / 1024) as usize;

fn open_7z(file: Joined) -> Result<sevenz_rust2::ArchiveReader<BufReader<Joined>>> {
    sevenz_rust2::ArchiveReader::new_with_memory_limit(BufReader::new(file), sevenz_rust2::Password::empty(), SEVENZ_MEMORY_KB)
        .map_err(|e| sevenz_err(&e))
}

/// A 7-Zip entry that is a link: Unix attributes in the high half, or a Windows reparse point.
fn sevenz_link(e: &sevenz_rust2::ArchiveEntry) -> bool {
    if !e.has_windows_attributes {
        return false;
    }
    let a = e.windows_attributes;
    (a & 0x400 != 0) || (a & 0x8000 != 0 && (a >> 16) & 0o170000 == 0o120000)
}

fn list_7z(file: Joined, l: &mut Lister) -> Result<()> {
    let r = open_7z(file)?;
    for f in &r.archive().files {
        if f.is_directory || f.is_anti_item || sevenz_link(f) {
            continue;
        }
        let crc = if f.has_crc { f.crc as u32 } else { 0 };
        l.add_crc(&f.name, Some(f.size), crc)?;
    }
    Ok(())
}

fn unpack_7z(file: Joined, u: &mut Unpacker) -> Result<()> {
    let mut r = open_7z(file)?;
    // Files in one solid block can only be reached by decoding what's before them. So a block
    // with nothing wanted left in it is abandoned, and one that has something is read through.
    let (block_of, mut left) = {
        let a = r.archive();
        let mut block_of: HashMap<String, usize> = HashMap::new();
        let mut left: HashMap<usize, usize> = HashMap::new();
        for (i, f) in a.files.iter().enumerate() {
            if f.is_directory || sevenz_link(f) {
                continue;
            }
            let Some(Some(b)) = a.stream_map.file_block_index.get(i) else { continue };
            block_of.insert(f.name.clone(), *b);
            if clean_name(&f.name).is_ok_and(|n| u.want.contains_key(&n)) {
                *left.entry(*b).or_default() += 1;
            }
        }
        (block_of, left)
    };
    let mut failure: Option<Error> = None;
    let outcome = r.for_each_entries_with_decision(|f, rd| {
        use sevenz_rust2::EntryDecision as D;
        let mut stop = |e: Error| {
            failure = Some(e);
            Err(sevenz_rust2::Error::Other("stopped".into()))
        };
        if u.want.is_empty() {
            return Ok(D::Stop);
        }
        if f.is_directory || sevenz_link(f) {
            return Ok(D::Continue);
        }
        let name = match clean_name(&f.name) {
            Ok(n) => n,
            Err(e) => return stop(e),
        };
        let block = block_of.get(&f.name).copied();
        if let Some(out) = u.want.get(&name).cloned() {
            let crc = if f.has_crc { Some(f.crc as u32) } else { None };
            if let Err(e) = u.copy_entry(&name, &out, rd, Some(f.size), crc) {
                return stop(e);
            }
            if let Some(b) = block
                && let Some(n) = left.get_mut(&b)
            {
                *n = n.saturating_sub(1);
            }
            return Ok(if u.want.is_empty() { D::Stop } else { D::Continue });
        }
        if block.is_none_or(|b| left.get(&b).copied().unwrap_or(0) == 0) {
            return Ok(D::SkipBlock);
        }
        if let Err(e) = u.discard(rd) {
            return stop(e);
        }
        Ok(D::Continue)
    });
    if let Some(e) = failure {
        return Err(e);
    }
    outcome.map_err(|e| sevenz_err(&e))
}

// ------------------------------------------------------------------------------- ZIP

fn open_zip_file(file: File) -> Result<zip::ZipArchive<Cursor<File>>> {
    check_zip_directory(&file)?;
    let cursor = Cursor::new(file)?;
    zip::ZipArchive::new(cursor).map_err(|e| zip_err(&e))
}

fn list_zip(file: File, l: &mut Lister) -> Result<()> {
    let mut z = open_zip_file(file)?;
    for i in 0..z.len() {
        let f = z.by_index_raw(i).map_err(|e| zip_err(&e))?;
        let name = f.name().map_err(|e| zip_err(&e))?.into_owned();
        if name.ends_with('/') || f.is_dir() || f.is_symlink() {
            continue;
        }
        if f.encrypted() {
            return Err(Error::Encrypted);
        }
        l.add_crc(&name, Some(f.size()), f.crc32())?;
    }
    Ok(())
}

fn unpack_zip(file: File, u: &mut Unpacker) -> Result<()> {
    let mut z = open_zip_file(file)?;
    for i in 0..z.len() {
        if u.want.is_empty() {
            break;
        }
        let (name, out) = {
            let f = z.by_index_raw(i).map_err(|e| zip_err(&e))?;
            let name = f.name().map_err(|e| zip_err(&e))?.into_owned();
            if name.ends_with('/') || f.is_dir() || f.is_symlink() {
                continue;
            }
            let (n, out, ok) = u.wanted(&name)?;
            if !ok {
                continue;
            }
            if f.encrypted() {
                return Err(Error::Encrypted);
            }
            (n, out)
        };
        let mut f = z.by_index(i).map_err(|e| zip_err(&e))?;
        let size = f.size();
        u.copy_entry(&name, &out, &mut f, Some(size), None)?;
    }
    Ok(())
}

// ------------------------------------------------------------------------------- RAR

fn rar_options() -> rars::ArchiveReadOptions<'static> {
    rars::ArchiveReadOptions::new().with_max_rar50_dictionary_bytes(MAX_DICTIONARY).with_max_header_count(MAX_ENTRIES as u64 * 4)
}

fn rar_link(meta: &rars::ArchiveMemberMeta) -> bool {
    meta.is_redirection || meta.file_attr & 0xF000 == 0xA000
}

fn list_rar(p: &Path, l: &mut Lister) -> Result<()> {
    let a = rars::ArchiveReader::read_path_with_options(p, rar_options()).map_err(|e| rar_err(&e))?;
    if a.has_encrypted_headers() {
        return Err(Error::Encrypted);
    }
    for m in a.members() {
        let meta = &m.meta;
        if meta.is_encrypted {
            return Err(Error::Encrypted);
        }
        if meta.is_directory || rar_link(meta) {
            continue;
        }
        l.add(&String::from_utf8_lossy(&meta.name), Some(meta.unpacked_size))?;
    }
    Ok(())
}

/// What the writers a RAR extraction hands out share.
struct RarShared {
    used: AtomicU64,
    limit: u64,
    tripped: AtomicBool,
    wrong_size: AtomicBool,
    written: Mutex<Vec<Written>>,
}

/// A file being written by a RAR extraction: written under a temporary name and put in place
/// when the extraction has verified it.
struct PageWriter {
    file: Option<(File, PathBuf, PathBuf, String)>,
    shared: Arc<RarShared>,
    n: u64,
    expect: Option<u64>,
}

impl Write for PageWriter {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        let used = self.shared.used.fetch_add(buf.len() as u64, Ordering::SeqCst) + buf.len() as u64;
        if used > self.shared.limit {
            self.shared.tripped.store(true, Ordering::SeqCst);
            return Err(Error::TooBig.into());
        }
        if let Some((f, ..)) = &mut self.file {
            f.write_all(buf)?;
        }
        self.n += buf.len() as u64;
        Ok(buf.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        if let Some((f, tmp, fin, out)) = self.file.take() {
            if self.expect.is_some_and(|e| e != self.n) {
                self.shared.wrong_size.store(true, Ordering::SeqCst);
                let _ = std::fs::remove_file(&tmp);
                return Err(Error::Damaged.into());
            }
            f.sync_all()?;
            drop(f);
            std::fs::rename(&tmp, &fin)?;
            self.shared.written.lock().unwrap_or_else(|e| e.into_inner()).push(Written { out, size: self.n });
        }
        Ok(())
    }
}

impl Drop for PageWriter {
    fn drop(&mut self) {
        if let Some((_, tmp, ..)) = self.file.take() {
            let _ = std::fs::remove_file(tmp);
        }
    }
}

fn unpack_rar(p: &Path, u: &mut Unpacker) -> Result<()> {
    let first = rars::ArchiveReader::read_path_with_options(p, rar_options()).map_err(|e| rar_err(&e))?;
    if first.has_encrypted_headers() {
        return Err(Error::Encrypted);
    }
    let shared = Arc::new(RarShared {
        used: AtomicU64::new(u.used),
        limit: u.limit,
        tripped: AtomicBool::new(false),
        wrong_size: AtomicBool::new(false),
        written: Mutex::new(Vec::new()),
    });
    let wants = Mutex::new(std::mem::take(&mut u.want));
    let dst = u.dst.clone();
    let refused: Mutex<Option<Error>> = Mutex::new(None);
    let open = |name: &[u8], is_dir: bool, link: bool, encrypted: bool, size: Option<u64>| -> Result<Option<PageWriter>> {
        if is_dir || link {
            return Ok(None);
        }
        let raw = String::from_utf8_lossy(name);
        let n = clean_name(&raw)?;
        let out = wants.lock().unwrap_or_else(|e| e.into_inner()).remove(&n);
        let Some(out) = out else { return Ok(None) };
        if encrypted {
            return Err(Error::Encrypted);
        }
        let (f, tmp, fin) = create_out(&dst, &out)?;
        Ok(Some(PageWriter { file: Some((f, tmp, fin, out)), shared: shared.clone(), n: 0, expect: size }))
    };
    let sink = || PageWriter { file: None, shared: shared.clone(), n: 0, expect: None };
    let refuse = |e: Error| {
        *refused.lock().unwrap_or_else(|x| x.into_inner()) = Some(e);
        rars::Error::InvalidArgument("refused")
    };
    let options = rar_options().with_max_total_output_bytes(u.limit);
    let result = if first.is_volume() && first.is_first_volume() != Some(false) {
        let probe = first.clone();
        let first_path = p.to_path_buf();
        let next = (1usize..).map(move |i| match probe.volume_path(&first_path, i) {
            Some(v) => rars::ArchiveReader::read_path_with_options(v, rar_options()),
            None => Err(rars::Error::MissingVolume),
        });
        first.extract_with_volumes(next, options, |meta| match open(&meta.name, meta.is_directory, false, false, None) {
            Ok(Some(w)) => Ok(Box::new(w) as Box<dyn Write>),
            Ok(None) => Ok(Box::new(sink()) as Box<dyn Write>),
            Err(e) => Err(refuse(e)),
        })
    } else {
        let solid = first.has_solid_flag();
        first
            .extract_with_control(options, |m| {
                if wants.lock().unwrap_or_else(|e| e.into_inner()).is_empty() {
                    return Ok(rars::ExtractionDecision::Stop);
                }
                let meta = &m.meta;
                match open(&meta.name, meta.is_directory, rar_link(meta), meta.is_encrypted, Some(meta.unpacked_size)) {
                    Ok(Some(w)) => Ok(rars::ExtractionDecision::Extract(Box::new(w))),
                    Ok(None) if solid && !meta.is_directory => Ok(rars::ExtractionDecision::Extract(Box::new(sink()))),
                    Ok(None) => Ok(rars::ExtractionDecision::Skip),
                    Err(e) => Err(refuse(e)),
                }
            })
            .map(|_| ())
    };
    u.used = shared.used.load(Ordering::SeqCst);
    u.written.extend(shared.written.lock().unwrap_or_else(|e| e.into_inner()).drain(..));
    u.want = wants.into_inner().unwrap_or_else(|e| e.into_inner());
    if let Some(e) = refused.into_inner().unwrap_or_else(|e| e.into_inner()) {
        return Err(e);
    }
    if shared.tripped.load(Ordering::SeqCst) {
        return Err(Error::TooBig);
    }
    if shared.wrong_size.load(Ordering::SeqCst) {
        return Err(Error::Damaged);
    }
    result.map_err(|e| rar_err(&e))
}

// ------------------------------------------------------------------------------- TAR and single files

/// Counts what has been read from a stream, for budgets, from outside the reader.
struct Counting<R> {
    inner: R,
    n: Arc<AtomicU64>,
}

impl<R: Read> Read for Counting<R> {
    fn read(&mut self, b: &mut [u8]) -> io::Result<usize> {
        let n = self.inner.read(b)?;
        self.n.fetch_add(n as u64, Ordering::Relaxed);
        Ok(n)
    }
}

/// A decompressor over a stream. Memory is bounded by the limits in the constants and by the
/// child's own limit.
fn decompress<'a, R: Read + 'a>(how: Compression, r: R) -> Result<Box<dyn Read + 'a>> {
    Ok(match how {
        Compression::Gz => Box::new(flate2::read::MultiGzDecoder::new(r)),
        Compression::Bz2 => Box::new(bzip2::read::MultiBzDecoder::new(r)),
        Compression::Xz => Box::new(lzma_rust2::XzReader::new_mem_limit(r, true, (MAX_DICTIONARY / 1024) as u32)),
        Compression::Zst => Box::new(ruzstd::decoding::StreamingDecoder::new(r).map_err(|_| Error::Damaged)?),
    })
}

/// Opens a compressed stream, and for a gzip the name its header holds.
pub(crate) fn open_single<'a, R: Read + 'a>(how: Compression, r: R) -> Result<(Box<dyn Read + 'a>, String)> {
    if how != Compression::Gz {
        return Ok((decompress(how, BufReader::new(r))?, String::new()));
    }
    let mut z = flate2::read::MultiGzDecoder::new(BufReader::new(r));
    // The header is read with the first bytes.
    let mut first = vec![0u8; 8192];
    let mut got = 0;
    while got < first.len() {
        match z.read(&mut first[got..]) {
            Ok(0) => break,
            Ok(n) => got += n,
            Err(e) => return Err(io_err(&e)),
        }
    }
    first.truncate(got);
    let name = z.header().map(|h| String::from_utf8_lossy(h.filename().unwrap_or(b"")).into_owned()).unwrap_or_default();
    Ok((Box::new(io::Cursor::new(first).chain(z)), name))
}

/// The name of the one file in a compressed file: this file's name without the last extension,
/// or else, when that leaves none, the extension of the name in a gzip's header.
pub(crate) fn single_name(p: &Path, in_header: &str) -> String {
    let base = name_of(p);
    let stem = match base.rfind('.') {
        Some(i) => &base[..i],
        None => &base[..],
    };
    let ext = |s: &str| -> String {
        let b = s.rsplit('/').next().unwrap_or(s);
        b.rfind('.').map(|i| b[i..].to_string()).unwrap_or_default()
    };
    let header_ext = ext(&in_header.replace('\\', "/"));
    if ext(stem).is_empty() && !header_ext.is_empty() {
        return format!("{stem}{header_ext}");
    }
    stem.to_string()
}

fn list_single(file: File, p: &Path, how: Compression, archive_len: u64, l: &mut Lister) -> Result<()> {
    let (mut size, mut crc) = (None, 0u32);
    let mut in_header = String::new();
    if how == Compression::Gz {
        let (_, header) = open_single(how, file.try_clone()?)?;
        in_header = header;
        if archive_len >= 8 {
            let mut tail = [0u8; 8];
            if crate::source::read_exact_at(&file, archive_len - 8, &mut tail).is_ok() {
                crc = u32::from_le_bytes([tail[0], tail[1], tail[2], tail[3]]);
                size = Some(u64::from(u32::from_le_bytes([tail[4], tail[5], tail[6], tail[7]])));
            }
        }
    } else {
        // Reading the start is enough to find out if it's what it claims to be.
        let (mut src, _) = open_single(how, file)?;
        let mut one = [0u8; 1];
        src.read(&mut one).map_err(|e| io_err(&e))?;
    }
    l.add_crc(&single_name(p, &in_header), size, crc)
}

fn list_tar(file: File, how: Option<Compression>, budget: u64, l: &mut Lister) -> Result<()> {
    match how {
        None => {
            let mut a = tar::Archive::new(file);
            let entries = a.entries_with_seek().map_err(|e| io_err(&e))?;
            walk_tar_list(entries, None, budget, l)
        }
        Some(how) => {
            let count = Arc::new(AtomicU64::new(0));
            let src = Counting { inner: decompress(how, BufReader::new(file))?, n: count.clone() };
            let mut a = tar::Archive::new(src);
            let entries = a.entries().map_err(|e| io_err(&e))?;
            walk_tar_list(entries, Some(&count), budget, l)
        }
    }
}

fn walk_tar_list<R: Read>(entries: tar::Entries<'_, R>, count: Option<&Arc<AtomicU64>>, budget: u64, l: &mut Lister) -> Result<()> {
    for e in entries {
        let e = e.map_err(|e| io_err(&e))?;
        let size = e.size();
        if e.header().entry_type() == tar::EntryType::Regular {
            let name = String::from_utf8_lossy(&e.path_bytes()).into_owned();
            l.add(&name, Some(size))?;
        }
        // Headers sit between the files in a compressed tar, so finding the next means reading
        // through this one. A scan stops once that's more than a glance.
        if let Some(c) = count
            && budget > 0
            && c.load(Ordering::Relaxed) + size > budget
        {
            l.out.partial = true;
            return Ok(());
        }
    }
    Ok(())
}

fn unpack_tar(file: File, how: Option<Compression>, u: &mut Unpacker) -> Result<()> {
    match how {
        None => {
            let mut a = tar::Archive::new(file);
            let entries = a.entries_with_seek().map_err(|e| io_err(&e))?;
            walk_tar_unpack(entries, u)
        }
        Some(how) => {
            let mut a = tar::Archive::new(decompress(how, BufReader::new(file))?);
            let entries = a.entries().map_err(|e| io_err(&e))?;
            walk_tar_unpack(entries, u)
        }
    }
}

fn walk_tar_unpack<R: Read>(entries: tar::Entries<'_, R>, u: &mut Unpacker) -> Result<()> {
    for e in entries {
        if u.want.is_empty() {
            break;
        }
        let mut e = e.map_err(|e| io_err(&e))?;
        if e.header().entry_type() != tar::EntryType::Regular {
            continue;
        }
        let raw = String::from_utf8_lossy(&e.path_bytes()).into_owned();
        let (n, out, ok) = u.wanted(&raw)?;
        if !ok {
            continue;
        }
        let size = e.size();
        u.copy_entry(&n, &out, &mut e, Some(size), None)?;
    }
    Ok(())
}

fn unpack_single(file: File, p: &Path, how: Compression, u: &mut Unpacker) -> Result<()> {
    let (mut src, header) = open_single(how, file)?;
    let (n, out, ok) = u.wanted(&single_name(p, &header))?;
    if !ok {
        return Err(Error::Damaged);
    }
    u.copy_entry(&n, &out, &mut src, None, None)
}

// ------------------------------------------------------------------------------- unpacking

/// Where a file named `out` is written in `dst`: a temporary name beside the final one, which
/// replaces nothing until the file is whole. `out` must be a plain relative path.
pub(crate) fn create_out(dst: &Path, out: &str) -> Result<(File, PathBuf, PathBuf)> {
    let rel = Path::new(out);
    if out.is_empty() || !rel.components().all(|c| matches!(c, Component::Normal(_))) {
        return Err(Error::Unsafe);
    }
    let fin = dst.join(rel);
    if let Some(d) = fin.parent() {
        std::fs::create_dir_all(d)?;
    }
    let mut tmp_name = fin.file_name().map(|n| n.to_os_string()).unwrap_or_default();
    tmp_name.push(".part");
    let tmp = fin.with_file_name(tmp_name);
    let _ = std::fs::remove_file(&tmp); // left by an unpack that was killed
    let f = std::fs::OpenOptions::new().write(true).create_new(true).open(&tmp)?;
    Ok((f, tmp, fin))
}

/// Writes wanted files into a folder it can't climb out of.
pub(crate) struct Unpacker {
    pub dst: PathBuf,
    pub want: HashMap<String, String>,
    pub limit: u64,
    pub used: u64,
    pub written: Vec<Written>,
    buf: Vec<u8>,
}

impl Unpacker {
    /// Says whether a file in the archive is one to unpack: its checked name, and where it goes.
    pub fn wanted(&self, raw: &str) -> Result<(String, String, bool)> {
        let name = clean_name(raw)?;
        match self.want.get(&name).cloned() {
            Some(out) => Ok((name, out, true)),
            None => Ok((name, String::new(), false)),
        }
    }

    /// Writes one file. `size`, when known, is what the headers promised: more than that is a
    /// bomb and less is damage. `crc` is the checksum, if there is one.
    pub fn copy_entry(&mut self, name: &str, out: &str, r: &mut dyn Read, size: Option<u64>, crc: Option<u32>) -> Result<()> {
        let (mut f, tmp, fin) = create_out(&self.dst, out)?;
        let result = (|| -> Result<u64> {
            let mut hasher = crc.map(|_| crc32fast::Hasher::new());
            let mut limit = self.limit.saturating_sub(self.used);
            if let Some(s) = size
                && s < limit
            {
                limit = s;
            }
            let n = self.copy_limited(&mut f, r, limit + 1, hasher.as_mut())?;
            if n > limit {
                return Err(Error::TooBig);
            }
            if size.is_some_and(|s| s != n) {
                return Err(Error::Damaged);
            }
            if let (Some(h), Some(want)) = (hasher, crc)
                && h.finalize() != want
            {
                return Err(Error::Damaged);
            }
            // What was promoted has to really be on disk.
            f.sync_all()?;
            Ok(n)
        })();
        drop(f);
        match result {
            Ok(n) => {
                std::fs::rename(&tmp, &fin)?;
                self.written.push(Written { out: out.to_string(), size: n });
                self.want.remove(name);
                Ok(())
            }
            Err(e) => {
                let _ = std::fs::remove_file(&tmp);
                Err(e)
            }
        }
    }

    /// Reads and drops what's in the way in a solid block, counting it against the limit.
    pub fn discard(&mut self, r: &mut dyn Read) -> Result<()> {
        let limit = self.limit.saturating_sub(self.used);
        let n = self.copy_limited(&mut io::sink(), r, limit + 1, None)?;
        if n > limit {
            return Err(Error::TooBig);
        }
        Ok(())
    }

    fn copy_limited(&mut self, w: &mut dyn Write, r: &mut dyn Read, limit: u64, mut hash: Option<&mut crc32fast::Hasher>) -> Result<u64> {
        if self.buf.is_empty() {
            self.buf = vec![0u8; 1 << 20];
        }
        let mut total = 0u64;
        while total < limit {
            let want = (limit - total).min(self.buf.len() as u64) as usize;
            let n = match r.read(&mut self.buf[..want]) {
                Ok(0) => break,
                Ok(n) => n,
                Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
                Err(e) => return Err(io_err(&e)),
            };
            w.write_all(&self.buf[..n]).map_err(|e| io_err(&e))?;
            if let Some(h) = hash.as_deref_mut() {
                h.update(&self.buf[..n]);
            }
            total += n as u64;
            self.used += n as u64;
        }
        Ok(total)
    }
}

/// Takes these files out of an archive into a folder, writing no more than `limit` bytes.
/// Files arrive whole or not at all. A file the archive doesn't hold is [`Error::Damaged`].
pub fn unpack_path(p: &Path, dst: &Path, want: &[Want], limit: u64) -> Result<Vec<Written>> {
    guarded(|| {
        if !dst.is_dir() {
            return Err(Error::Unavailable);
        }
        let (file, head) = head_of(p)?;
        let mut u = Unpacker {
            dst: dst.to_path_buf(),
            want: want.iter().map(|w| (w.name.clone(), w.out.clone())).collect(),
            limit: limit.min(MAX_UNPACKED),
            used: 0,
            written: Vec::new(),
            buf: Vec::new(),
        };
        match sniff(&head, &name_of(p)) {
            Kind::SevenZ => unpack_7z(Joined::open(p)?, &mut u)?,
            Kind::Zip => unpack_zip(file, &mut u)?,
            Kind::Rar => unpack_rar(p, &mut u)?,
            Kind::Tar => unpack_tar(file, None, &mut u)?,
            Kind::Single(how) => unpack_single(file, p, how, &mut u)?,
            Kind::TarCompressed(how) => unpack_tar(file, Some(how), &mut u)?,
            Kind::Djvu | Kind::Unknown => return Err(Error::Damaged),
        }
        if !u.want.is_empty() {
            return Err(Error::Damaged);
        }
        Ok(u.written)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Far more out than in, without being enormous by itself, is refused; a disc full of blank
    /// space is fine.
    #[test]
    fn absurd_ratio() {
        let l = Lister { total: RATIO_FLOOR + 1, ..Lister::default() };
        assert_eq!(l.done(1).unwrap_err(), Error::TooBig);
        let l = Lister { total: 700 << 20, ..Lister::default() };
        assert!(l.done(1).is_ok());
    }

    /// The worker's own errors don't leak its words, and it can't be talked into anything by its
    /// input.
    #[test]
    fn worker_answers_only_with_codes() {
        assert_eq!(io_err(&io::Error::from(io::ErrorKind::UnexpectedEof)).code(), "damaged");
        // A worker that stopped says nothing lasting about the file; a damaged file does.
        assert!(Error::WorkerGone.transient() && !Error::Damaged.transient());
        assert_eq!(Error::WorkerGone.code(), Error::Damaged.code());
        assert_eq!(Error::from_code("rubbish"), Error::Unavailable);
        for e in [Error::Encrypted, Error::Unsafe, Error::TooBig, Error::TooMany, Error::Method, Error::NoSpace, Error::TimedOut] {
            assert_eq!(Error::from_code(e.code()), e);
            assert!(!e.to_string().contains('/'), "a message holds no path");
        }
        let bad = Listing { entries: vec![Entry { name: "../evil".into(), size: None, crc: 0 }], partial: false };
        assert_eq!(bad.check().unwrap_err(), Error::Unsafe);
    }
}
