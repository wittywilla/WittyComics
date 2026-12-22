// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! A comic opened straight from a file: no library, scan or server is needed.

use crate::comicinfo::{self, ComicInfo};
use crate::describe::{Described, describe, in_manga_folder};
use crate::djvu::Djvu;
use crate::{
    Cancel, Error, Kind, LIST_TIMEOUT, Page, Result, Runner, SCAN_BUDGET, UnpackedComic, Want, ZipComic, comic_dir, sniff_source,
    unpacked_page_bytes,
};
use sha1::{Digest, Sha1};
use std::fs::File;
use std::path::{Path, PathBuf};
use std::sync::Arc;

fn is_info(name: &str) -> bool {
    name.to_ascii_lowercase().rsplit('/').next() == Some("comicinfo.xml")
}

/// Takes ComicInfo.xml out of an archive file, if it has one.
pub fn info_in_archive(runner: &Runner, path: &Path, root: &Path, key: &str, cancel: &Cancel) -> Result<Option<Vec<u8>>> {
    let listing = runner.list(path, SCAN_BUDGET, cancel)?;
    let Some(name) = listing.names().find(|n| is_info(n)).map(str::to_string) else {
        return Ok(None);
    };
    let dir = comic_dir(root, key);
    std::fs::create_dir_all(&dir)?;
    let out = dir.join("comicinfo.xml");
    let _ = std::fs::remove_file(&out);
    let want = [Want { name, out: "comicinfo.xml".into() }];
    runner.unpack(path, &dir, &want, comicinfo::MAX_BYTES, LIST_TIMEOUT, cancel)?;
    let bytes = std::fs::read(&out)?;
    let _ = std::fs::remove_file(&out);
    Ok(Some(bytes))
}

enum Inside {
    Zip(Box<ZipComic<File>>),
    Unpacked(UnpackedComic),
    Djvu { djvu: Arc<Djvu>, pages: usize },
}

/// One comic file.
pub struct Comic {
    inside: Inside,
    path: PathBuf,
    cache_root: PathBuf,
    key: String,
    runner: Runner,
}

/// Names a file for the cache: its path, size and time, so a changed file is read afresh.
fn key_of(path: &Path) -> Result<String> {
    let m = std::fs::metadata(path)?;
    let when = m.modified().ok().and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok()).map_or(0, |d| d.as_nanos());
    let mut h = Sha1::new();
    h.update(path.as_os_str().as_encoded_bytes());
    h.update(m.len().to_le_bytes());
    h.update(when.to_le_bytes());
    Ok(h.finalize().iter().map(|b| format!("{b:02x}")).collect())
}

impl Comic {
    /// Opens a comic by what its bytes are. Pages that have to be unpacked or drawn go under
    /// `cache_root`. DjVu books need `djvu` ([`Error::NeedsDjVu`] without it).
    pub fn open_path(path: &Path, cache_root: &Path, runner: Runner, djvu: Option<Arc<Djvu>>, cancel: &Cancel) -> Result<Self> {
        let key = key_of(path)?;
        let name = path.file_name().and_then(|n| n.to_str()).unwrap_or_default();
        let inside = match sniff_source(&File::open(path)?, name)? {
            Kind::Zip => Inside::Zip(Box::new(ZipComic::open(File::open(path)?)?)),
            Kind::Djvu => {
                let djvu = djvu.filter(|d| d.can_draw()).ok_or(Error::NeedsDjVu)?;
                let pages = djvu.pages(path, cancel);
                Inside::Djvu { djvu, pages }
            }
            Kind::Unknown => return Err(Error::Damaged),
            _ => Inside::Unpacked(UnpackedComic::open(path, &key, cache_root, runner.clone(), cancel)?),
        };
        Ok(Self { inside, path: path.to_path_buf(), cache_root: cache_root.to_path_buf(), key, runner })
    }

    /// How many pages it has.
    pub fn pages(&self) -> usize {
        match &self.inside {
            Inside::Zip(z) => z.pages().len(),
            Inside::Unpacked(u) => u.pages().len(),
            Inside::Djvu { pages, .. } => *pages,
        }
    }

    /// Page `n`, counting from 0.
    pub fn page(&mut self, n: usize, cancel: &Cancel) -> Result<Page> {
        match &mut self.inside {
            Inside::Zip(z) => z.read_page(n),
            Inside::Unpacked(u) => u.page(n, cancel),
            Inside::Djvu { djvu, pages } => {
                if n >= *pages {
                    return Err(Error::NoSuchPage);
                }
                unpacked_page_bytes(&djvu.page_file(&self.cache_root, &self.key, &self.path, n, cancel)?)
            }
        }
    }

    /// What its ComicInfo.xml says, when it has one.
    pub fn info(&mut self, cancel: &Cancel) -> Result<Option<ComicInfo>> {
        let bytes = match &mut self.inside {
            Inside::Zip(z) => z.read_named(is_info, comicinfo::MAX_BYTES)?,
            Inside::Unpacked(_) => info_in_archive(&self.runner, &self.path, &self.cache_root, &self.key, cancel)?,
            Inside::Djvu { .. } => None,
        };
        Ok(bytes.map(|b| comicinfo::parse(&b)))
    }

    /// What a library would keep of it ([`describe`]), with its page count.
    pub fn describe(&mut self, cancel: &Cancel) -> Result<Described> {
        let info = self.info(cancel)?.unwrap_or_default();
        let path = self.path.to_string_lossy().into_owned();
        let mut d = describe(&info, &path, in_manga_folder(&path));
        d.fields.insert("pages".into(), self.pages().into());
        Ok(d)
    }
}
