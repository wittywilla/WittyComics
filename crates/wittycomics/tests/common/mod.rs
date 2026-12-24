// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
#![allow(dead_code, missing_docs)]

//! A stand-in for the server and comics made up in code: what the module asks of the host is
//! answered from memory, and every read is written down.

use std::collections::{HashMap, HashSet};
use std::io::Write;
use std::sync::{Arc, Mutex};
use wittycomics::model::Fail;
use wittycomics::ranges::{FileRef, Fut, Hosting, MAX_READ};

/// One item's files: a name and its bytes.
pub type Files = Vec<(String, Vec<u8>)>;

/// The server, as far as the module can tell.
#[derive(Default)]
pub struct Server {
    items: Mutex<HashMap<String, Files>>,
    hidden: Mutex<HashSet<String>>,
    /// Every read of a file: the item, the offset and how many bytes came back.
    pub reads: Mutex<Vec<(String, u64, u64)>>,
}

impl Server {
    pub fn new() -> Arc<Server> {
        Arc::new(Server::default())
    }

    pub fn put(&self, item: &str, files: Files) {
        self.items.lock().unwrap().insert(item.to_string(), files);
    }

    pub fn hide(&self, item: &str) {
        self.hidden.lock().unwrap().insert(item.to_string());
    }

    pub fn read_bytes(&self) -> u64 {
        self.reads.lock().unwrap().iter().map(|r| r.2).sum()
    }

    pub fn read_calls(&self) -> usize {
        self.reads.lock().unwrap().len()
    }

    pub fn clear_reads(&self) {
        self.reads.lock().unwrap().clear();
    }
}

impl Hosting for Server {
    fn files<'a>(&'a self, item: &'a str) -> Fut<'a, Result<Vec<FileRef>, Fail>> {
        Box::pin(async move {
            if self.hidden.lock().unwrap().contains(item) {
                return Err(Fail::not_found());
            }
            let items = self.items.lock().unwrap();
            let files = items.get(item).ok_or_else(Fail::not_found)?;
            Ok(files
                .iter()
                .enumerate()
                .map(|(i, (name, b))| FileRef { index: i as i64, size: b.len() as u64, name: name.clone(), path: name.clone() })
                .collect())
        })
    }

    fn read<'a>(&'a self, item: &'a str, index: i64, start: u64, len: u64) -> Fut<'a, Result<Vec<u8>, Fail>> {
        Box::pin(async move {
            assert!(len <= MAX_READ, "a read of {len} bytes is more than the host's 4 MiB");
            let items = self.items.lock().unwrap();
            let files = items.get(item).ok_or_else(Fail::not_found)?;
            let b = &files.get(index as usize).ok_or_else(Fail::not_found)?.1;
            let from = (start as usize).min(b.len());
            let to = (from + len as usize).min(b.len());
            self.reads.lock().unwrap().push((item.to_string(), start, (to - from) as u64));
            Ok(b[from..to].to_vec())
        })
    }
}

pub fn host(s: &Arc<Server>) -> Arc<dyn Hosting> {
    s.clone()
}

/// Bytes that don't compress and that nobody has to remember: the same for the same seed.
pub fn noise(seed: u32, n: usize) -> Vec<u8> {
    let mut x = seed.wrapping_mul(2_654_435_761).wrapping_add(1);
    (0..n)
        .map(|_| {
            x ^= x << 13;
            x ^= x >> 17;
            x ^= x << 5;
            (x >> 8) as u8
        })
        .collect()
}

/// A made-up PNG of about `n` bytes: its signature, then noise. Browsers wouldn't draw it; the
/// module only looks at its first bytes.
pub fn png(tag: u32, n: usize) -> Vec<u8> {
    let mut v = vec![0x89, b'P', b'N', b'G', 0x0d, 0x0a, 0x1a, 0x0a];
    v.extend(noise(tag, n));
    v
}

/// A real page of one tone of red with a dark square, which a poster can be made of.
pub fn drawing(red: u8) -> Vec<u8> {
    let page = image::RgbImage::from_fn(200, 300, |x, y| {
        image::Rgb(if (40..120).contains(&x) && (60..180).contains(&y) { [0, 0, 0] } else { [red, 120, 120] })
    });
    let mut out = std::io::Cursor::new(Vec::new());
    page.write_to(&mut out, image::ImageFormat::Png).unwrap();
    out.into_inner()
}

/// The tone of red of a poster made from [`drawing`], to the nearest 50.
pub fn tone(poster: &[u8]) -> u8 {
    let red = image::load_from_memory(poster).unwrap().to_rgb8().get_pixel(5, 5).0[0];
    (red + 25) / 50 * 50
}

pub fn jpeg(tag: u32, n: usize) -> Vec<u8> {
    let mut v = vec![0xff, 0xd8, 0xff, 0xe0];
    v.extend(noise(tag, n));
    v
}

pub fn zip(files: &[(&str, &[u8])]) -> Vec<u8> {
    let mut w = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
    for (name, data) in files {
        let o = zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Deflated);
        w.start_file(*name, o).unwrap();
        w.write_all(data).unwrap();
    }
    w.finish().unwrap().into_inner()
}

/// An uncompressed TAR with the files as they are named.
pub fn tar(files: &[(&str, &[u8])]) -> Vec<u8> {
    let mut out = Vec::new();
    for (name, data) in files {
        let mut h = tar::Header::new_gnu();
        let n = name.as_bytes();
        h.as_old_mut().name[..n.len()].copy_from_slice(n);
        h.set_entry_type(tar::EntryType::Regular);
        h.set_mode(0o644);
        h.set_size(data.len() as u64);
        h.set_cksum();
        out.extend_from_slice(h.as_bytes());
        out.extend_from_slice(data);
        out.extend(std::iter::repeat_n(0u8, (512 - data.len() % 512) % 512));
    }
    out.extend(std::iter::repeat_n(0u8, 1024));
    out
}

pub fn fixture(name: &str) -> Vec<u8> {
    let p = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../witty-comic/tests/testdata").join(name);
    std::fs::read(&p).unwrap_or_else(|e| panic!("{}: {e}", p.display()))
}
