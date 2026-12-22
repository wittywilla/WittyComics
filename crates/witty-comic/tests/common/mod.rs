// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
#![allow(dead_code, missing_docs)]

use std::io::Write;
use std::path::{Path, PathBuf};

/// A fixture made by the real tools (7-Zip and RAR), since nothing here writes those.
pub fn fixture(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/testdata").join(name)
}

pub fn write(p: &Path, data: &[u8]) -> PathBuf {
    std::fs::create_dir_all(p.parent().unwrap()).unwrap();
    std::fs::write(p, data).unwrap();
    p.to_path_buf()
}

pub fn entry_names(l: &witty_comic::Listing) -> Vec<String> {
    let mut v: Vec<String> = l.entries.iter().map(|e| e.name.clone()).collect();
    v.sort();
    v
}

pub fn join(v: &[String]) -> String {
    v.join(" | ")
}

pub struct ZipFile<'a> {
    pub name: &'a str,
    pub data: &'a [u8],
    pub symlink: bool,
}

pub fn zf<'a>(name: &'a str, data: &'a [u8]) -> ZipFile<'a> {
    ZipFile { name, data, symlink: false }
}

pub fn zip_bytes(files: &[ZipFile]) -> Vec<u8> {
    let mut w = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
    for f in files {
        let o = zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Deflated);
        if f.symlink {
            w.add_symlink(f.name, std::str::from_utf8(f.data).unwrap(), o).unwrap();
        } else if f.name.ends_with('/') {
            w.add_directory(f.name, o).unwrap();
        } else {
            w.start_file(f.name, o).unwrap();
            w.write_all(f.data).unwrap();
        }
    }
    w.finish().unwrap().into_inner()
}

pub struct TarFile<'a> {
    pub name: &'a str,
    pub data: &'a [u8],
    pub kind: tar::EntryType,
    pub link: &'a str,
}

pub fn tf<'a>(name: &'a str, data: &'a [u8]) -> TarFile<'a> {
    TarFile { name, data, kind: tar::EntryType::Regular, link: "" }
}

/// A tar whose names are written as they are, `..` and all: the tar crate's own writer would
/// refuse them.
pub fn tar_bytes(files: &[TarFile]) -> Vec<u8> {
    let mut out = Vec::new();
    for f in files {
        let mut h = tar::Header::new_gnu();
        {
            let old = h.as_old_mut();
            let n = f.name.as_bytes();
            old.name[..n.len().min(100)].copy_from_slice(&n[..n.len().min(100)]);
            let l = f.link.as_bytes();
            old.linkname[..l.len().min(100)].copy_from_slice(&l[..l.len().min(100)]);
        }
        h.set_entry_type(f.kind);
        h.set_mode(0o644);
        h.set_size(f.data.len() as u64);
        h.set_cksum();
        out.extend_from_slice(h.as_bytes());
        out.extend_from_slice(f.data);
        let pad = (512 - f.data.len() % 512) % 512;
        out.extend(std::iter::repeat_n(0u8, pad));
    }
    out.extend(std::iter::repeat_n(0u8, 1024));
    out
}

pub fn gz_bytes(data: &[u8], name: &str) -> Vec<u8> {
    let mut b = flate2::GzBuilder::new();
    if !name.is_empty() {
        b = b.filename(name);
    }
    let mut w = b.write(Vec::new(), flate2::Compression::default());
    w.write_all(data).unwrap();
    w.finish().unwrap()
}

pub fn bz_bytes(data: &[u8]) -> Vec<u8> {
    let mut w = bzip2::write::BzEncoder::new(Vec::new(), bzip2::Compression::default());
    w.write_all(data).unwrap();
    w.finish().unwrap()
}

pub fn xz_bytes(data: &[u8]) -> Vec<u8> {
    let mut w = lzma_rust2::XzWriter::new(Vec::new(), lzma_rust2::XzOptions::with_preset(1)).unwrap();
    w.write_all(data).unwrap();
    w.finish().unwrap()
}

pub fn zst_bytes(data: &[u8]) -> Vec<u8> {
    ruzstd::encoding::compress_to_vec(data, ruzstd::encoding::CompressionLevel::Fastest)
}

/// A few bytes that read as a picture of each kind.
pub fn png(tag: u8) -> Vec<u8> {
    let mut v = vec![0x89, b'P', b'N', b'G', 0x0d, 0x0a, 0x1a, 0x0a];
    v.extend_from_slice(&[tag; 32]);
    v
}

pub fn jpeg(tag: u8) -> Vec<u8> {
    let mut v = vec![0xff, 0xd8, 0xff, 0xe0];
    v.extend_from_slice(&[tag; 32]);
    v
}

pub fn tmp() -> tempfile::TempDir {
    tempfile::tempdir().unwrap()
}
