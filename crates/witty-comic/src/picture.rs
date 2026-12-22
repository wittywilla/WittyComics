// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

use crate::MAX_PAGE_ANSWER;
use crate::error::{Error, Result};

/// A kind of picture that is shown as it is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Picture {
    /// JPEG.
    Jpeg,
    /// PNG.
    Png,
    /// GIF.
    Gif,
    /// WebP.
    WebP,
    /// AVIF.
    Avif,
    /// BMP.
    Bmp,
    /// JPEG XL: read here, and shown as a JPEG.
    Jxl,
    /// TIFF: read here, and shown as a JPEG.
    Tiff,
    /// HEIC or HEIF: read here, and shown as a JPEG.
    Heic,
    /// JPEG 2000: read here, and shown as a JPEG.
    Jp2,
}

impl Picture {
    /// The content type to send it with.
    pub fn content_type(self) -> &'static str {
        match self {
            Picture::Jpeg => "image/jpeg",
            Picture::Png => "image/png",
            Picture::Gif => "image/gif",
            Picture::WebP => "image/webp",
            Picture::Avif => "image/avif",
            Picture::Bmp => "image/bmp",
            Picture::Jxl => "image/jxl",
            Picture::Tiff => "image/tiff",
            Picture::Heic => "image/heic",
            Picture::Jp2 => "image/jp2",
        }
    }
}

/// Which picture a page is, by its first bytes: the name it came with means nothing (a PNG
/// called `000.jpg` is a PNG).
pub fn sniff_picture(b: &[u8]) -> Option<Picture> {
    if b.starts_with(&[0xff, 0xd8, 0xff]) {
        Some(Picture::Jpeg)
    } else if b.starts_with(&[0x89, b'P', b'N', b'G', 0x0d, 0x0a, 0x1a, 0x0a]) {
        Some(Picture::Png)
    } else if b.starts_with(b"GIF87a") || b.starts_with(b"GIF89a") {
        Some(Picture::Gif)
    } else if b.len() >= 12 && &b[..4] == b"RIFF" && &b[8..12] == b"WEBP" {
        Some(Picture::WebP)
    } else if is_avif(b) {
        Some(Picture::Avif)
    } else if b.len() >= 14 && b.starts_with(b"BM") {
        Some(Picture::Bmp)
    } else if b.starts_with(&[0xff, 0x0a]) || b.starts_with(&[0, 0, 0, 0x0c, b'J', b'X', b'L', b' ', 0x0d, 0x0a, 0x87, 0x0a]) {
        Some(Picture::Jxl)
    } else if b.len() >= 8 && (b.starts_with(b"II*\0") || b.starts_with(b"MM\0*") || b.starts_with(b"II+\0") || b.starts_with(b"MM\0+")) {
        Some(Picture::Tiff)
    } else if is_heic(b) {
        Some(Picture::Heic)
    } else if b.starts_with(&[0, 0, 0, 0x0c, b'j', b'P', b' ', b' ', 0x0d, 0x0a, 0x87, 0x0a]) || b.starts_with(&[0xff, 0x4f, 0xff, 0x51]) {
        Some(Picture::Jp2)
    } else {
        None
    }
}

/// An ISO box file whose major or compatible brand is one of HEIC's.
fn is_heic(b: &[u8]) -> bool {
    if b.len() < 16 || &b[4..8] != b"ftyp" {
        return false;
    }
    let size = u32::from_be_bytes([b[0], b[1], b[2], b[3]]) as usize;
    let end = size.clamp(16, b.len().min(256));
    let brand = |at: usize| matches!(&b[at..at + 4], b"heic" | b"heix" | b"hevc" | b"hevx" | b"heim" | b"heis");
    brand(8) || (16..=end.saturating_sub(4)).step_by(4).any(brand)
}

/// An ISO box file whose major or compatible brand is `avif` or `avis`.
fn is_avif(b: &[u8]) -> bool {
    if b.len() < 16 || &b[4..8] != b"ftyp" {
        return false;
    }
    let size = u32::from_be_bytes([b[0], b[1], b[2], b[3]]) as usize;
    let end = size.clamp(16, b.len().min(256));
    let brand = |at: usize| matches!(&b[at..at + 4], b"avif" | b"avis");
    if brand(8) {
        return true;
    }
    // Compatible brands start after the major brand and its version.
    (16..=end.saturating_sub(4)).step_by(4).any(brand)
}

/// A page: its bytes and the content type to send them with.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Page {
    /// The picture's bytes, as they are in the comic (what a browser can't show is a JPEG).
    pub bytes: Vec<u8>,
    /// Its content type, from its bytes.
    pub content_type: &'static str,
}

impl Page {
    /// Checks and wraps a page's bytes: not above [`MAX_PAGE_ANSWER`], and a picture.
    pub fn new(bytes: Vec<u8>) -> Result<Page> {
        if bytes.len() as u64 > MAX_PAGE_ANSWER {
            return Err(Error::PageTooBig);
        }
        match sniff_picture(&bytes) {
            // What a browser can't show is converted to JPEG: JPEG XL, TIFF, HEIC and JPEG 2000 are read here.
            Some(p @ (Picture::Jxl | Picture::Tiff | Picture::Heic | Picture::Jp2)) => {
                let jpeg = crate::convert::page_jpeg(p, &bytes)?;
                if jpeg.len() as u64 > MAX_PAGE_ANSWER {
                    return Err(Error::PageTooBig);
                }
                Ok(Page { bytes: jpeg, content_type: "image/jpeg" })
            }
            None => Err(Error::Picture),
            Some(p) => Ok(Page { bytes, content_type: p.content_type() }),
        }
    }
}

/// The width and height of a picture, from as much of its start as is given. None: it doesn't say there.
pub fn picture_size(start: &[u8]) -> Option<(u32, u32)> {
    let s = imagesize::blob_size(start).ok()?;
    let side = |n: usize| u32::try_from(n).ok().filter(|&n| n > 0);
    Some((side(s.width)?, side(s.height)?))
}
