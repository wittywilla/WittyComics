// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

use crate::error::Result;
use crate::source::{RandomAccess, read_exact_at};

/// How a single file, or a TAR, is compressed.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Compression {
    /// gzip.
    Gz,
    /// bzip2.
    Bz2,
    /// xz.
    Xz,
    /// Zstandard.
    Zst,
}

/// What a file is, by what its bytes are rather than what it is called.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Kind {
    /// ZIP: read in place.
    Zip,
    /// 7-Zip.
    SevenZ,
    /// RAR.
    Rar,
    /// An uncompressed TAR.
    Tar,
    /// One file compressed by itself.
    Single(Compression),
    /// A TAR compressed as a whole.
    TarCompressed(Compression),
    /// A DjVu book.
    Djvu,
    /// None of these.
    Unknown,
}

/// How much of the start of a file [`sniff`] looks at.
pub const SNIFF_LEN: usize = 512;

/// Suffixes of archive names, longest first where one ends another.
const SUFFIXES: &[(&str, Kind)] = &[
    (".7z", Kind::SevenZ),
    (".7z.001", Kind::SevenZ),
    (".cb7.001", Kind::SevenZ),
    (".zip", Kind::Zip),
    (".rar", Kind::Rar),
    (".tar", Kind::Tar),
    (".tar.gz", Kind::TarCompressed(Compression::Gz)),
    (".tgz", Kind::TarCompressed(Compression::Gz)),
    (".gz", Kind::Single(Compression::Gz)),
    (".tar.bz2", Kind::TarCompressed(Compression::Bz2)),
    (".tbz2", Kind::TarCompressed(Compression::Bz2)),
    (".tbz", Kind::TarCompressed(Compression::Bz2)),
    (".bz2", Kind::Single(Compression::Bz2)),
    (".tar.xz", Kind::TarCompressed(Compression::Xz)),
    (".txz", Kind::TarCompressed(Compression::Xz)),
    (".xz", Kind::Single(Compression::Xz)),
    (".tar.zst", Kind::TarCompressed(Compression::Zst)),
    (".tzst", Kind::TarCompressed(Compression::Zst)),
    (".zst", Kind::Single(Compression::Zst)),
];

/// What a file name says, for the compressed kinds that have no signature to say whether they
/// hold a TAR. Comic names (.cbz and the rest) say nothing: [`Kind::Unknown`].
pub fn name_kind(name: &str) -> Kind {
    match_suffix(name).0
}

/// Looks at the first bytes, since files get renamed: a `.cbr` that is really a ZIP works. The
/// name decides only what has no signature (whether a compressed file holds a TAR).
pub fn sniff(head: &[u8], name: &str) -> Kind {
    let mut by_name = name_kind(name);
    if by_name == Kind::Unknown && head.len() >= 262 && &head[257..262] == b"ustar" {
        by_name = Kind::Tar; // named something else, a comic's .cbt for one
    }
    let compressed = |how: Compression| match by_name {
        Kind::TarCompressed(_) => Kind::TarCompressed(how),
        _ => Kind::Single(how),
    };
    if head.starts_with(&[b'7', b'z', 0xbc, 0xaf, 0x27, 0x1c]) {
        Kind::SevenZ
    } else if head.starts_with(b"PK\x03\x04") || head.starts_with(b"PK\x05\x06") {
        Kind::Zip
    } else if head.starts_with(b"Rar!\x1a\x07") {
        Kind::Rar
    } else if head.starts_with(&[0x1f, 0x8b]) {
        compressed(Compression::Gz)
    } else if head.starts_with(b"BZh") {
        compressed(Compression::Bz2)
    } else if head.starts_with(&[0xfd, b'7', b'z', b'X', b'Z', 0]) {
        compressed(Compression::Xz)
    } else if head.starts_with(&[0x28, 0xb5, 0x2f, 0xfd]) {
        compressed(Compression::Zst)
    } else if head.len() >= 16 && head.starts_with(b"AT&TFORM") && matches!(&head[12..16], b"DJVU" | b"DJVM" | b"DJVI") {
        Kind::Djvu
    } else if by_name == Kind::Tar {
        Kind::Tar
    } else {
        // The name only decides the kinds with no signature.
        match by_name {
            Kind::TarCompressed(_) | Kind::Single(_) | Kind::Tar => by_name,
            _ => Kind::Unknown,
        }
    }
}

/// [`sniff`] on the start of a source.
pub fn sniff_source<S: RandomAccess + ?Sized>(src: &S, name: &str) -> Result<Kind> {
    let len = src.len()?.min(SNIFF_LEN as u64) as usize;
    let mut head = vec![0u8; len];
    read_exact_at(src, 0, &mut head)?;
    Ok(sniff(&head, name))
}

/// The kind of archive a name says it is, and how long the part that says so is.
fn match_suffix(name: &str) -> (Kind, usize) {
    let n = name.to_lowercase();
    let mut best = (Kind::Unknown, 0);
    for (suffix, kind) in SUFFIXES {
        if n.ends_with(suffix) && suffix.len() > best.1 {
            best = (*kind, suffix.len());
        }
    }
    best
}

/// The number of a split 7-Zip volume (`name.7z.001`, `name.cb7.002`), and what its name is
/// without the number.
pub(crate) fn volume_number(name: &str) -> Option<(&str, u32)> {
    let (stem, digits) = name.rsplit_once('.')?;
    if !(3..=6).contains(&digits.len()) || !digits.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let low = stem.to_ascii_lowercase();
    (low.ends_with(".7z") || low.ends_with(".cb7")).then_some((stem, digits.parse().ok()?))
}

/// The names the later parts of a split 7-Zip archive would have, when `name` is its first part
/// (`name.cb7.001`), as many as are read; empty for anything else.
pub fn later_volumes(name: &str) -> Vec<String> {
    let Some((stem, 1)) = volume_number(name) else { return Vec::new() };
    let width = name.len() - stem.len() - 1;
    (2..=crate::MAX_VOLUMES).map(|n| format!("{stem}.{n:0width$}")).collect()
}

/// A later part of a split archive (`name.part2.rar` or `name.7z.002` and on): they are read
/// through the first part, and aren't archives by themselves.
pub fn is_later_volume(name: &str) -> bool {
    if let Some((_, n)) = volume_number(name) {
        return n > 1;
    }
    let n = name.to_lowercase();
    let Some(stem) = n.strip_suffix(".rar") else { return false };
    let Some(at) = stem.rfind(".part") else { return false };
    let digits = &stem[at + 5..];
    if digits.is_empty() || !digits.bytes().all(|b| b.is_ascii_digit()) {
        return false;
    }
    let d = digits.trim_start_matches('0');
    !d.is_empty() && d != "1"
}

/// An archive's name without what makes it an archive: `Book.tar.gz`, `Book.part1.rar` and
/// `Book.7z.001` are all `Book`. Tags in the name stay.
pub fn base_name(name: &str) -> String {
    let (kind, n) = match_suffix(name);
    if kind == Kind::Unknown {
        let last = name.rsplit(['/', '\\']).next().unwrap_or(name);
        return match last.rfind('.') {
            Some(i) => name[..name.len() - (last.len() - i)].to_string(),
            None => name.to_string(),
        };
    }
    let base = &name[..name.len() - n];
    if kind == Kind::Rar {
        let low = base.to_lowercase();
        if let Some(at) = low.rfind(".part") {
            let digits = &low[at + 5..];
            if !digits.is_empty() && digits.bytes().all(|b| b.is_ascii_digit()) && digits.trim_start_matches('0') == "1" {
                return base[..at].to_string();
            }
        }
    }
    base.to_string()
}
