// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Reads comics page by page: ZIP in place, RAR, 7-Zip, TAR (and compressed TAR) and DjVu, all in Rust with nothing to install.
//!
//! The crate has no network and no async code. Input is a [`RandomAccess`] source, so a ZIP
//! comic is read with a few ranged reads (its directory, then one entry). Formats that can only
//! be read from their start are unpacked into a cache folder the caller names, by a short-lived
//! child process (see [`worker`]) because a crafted archive can make a decoder panic or ask for
//! all the memory there is.
//!
//! Errors carry stable codes and never a path or a file name.

mod archive;
mod cache;
#[cfg(feature = "library")]
pub mod comicinfo;
pub mod convert;
#[cfg(feature = "library")]
pub mod describe;
pub mod djvu;
mod error;
#[cfg(feature = "library")]
pub mod export;
pub mod formats;
#[cfg(feature = "store")]
pub mod kept;
mod kind;
#[cfg(feature = "library")]
pub mod named;
mod names;
#[cfg(feature = "library")]
mod open;
mod picture;
#[cfg(feature = "library")]
pub mod places;
mod proc;
#[cfg(feature = "library")]
pub mod shelf;
mod source;
#[cfg(feature = "store")]
pub mod store;
mod unpacked;
mod volumes;
pub mod worker;
mod zipcomic;

pub use archive::{Entry, Listing, Want, Written, clean_name, list_path, unpack_path};
pub use cache::{comic_dir, trim_cache};
pub use error::{Error, Result};
pub use kind::{Compression, Kind, base_name, is_later_volume, later_volumes, name_kind, sniff, sniff_source};
pub use names::{ListCache, comic_page_ext, is_web_page, natural_less, page_names, zip_page_names};
#[cfg(feature = "library")]
pub use open::{Comic, info_in_archive};
pub use picture::{Page, Picture, picture_size, sniff_picture};
pub use proc::Cancel;
pub use source::{Cursor, RandomAccess, read_exact_at, spool};
pub use unpacked::{Runner, UnpackedComic, unpacked_page_bytes};
pub use zipcomic::ZipComic;

use std::time::Duration;

/// The most entries an archive may hold. Far above any comic: a few hundred pages.
pub const MAX_ENTRIES: usize = 10_000;
/// The most an archive may unpack to: above several dual-layer discs; the cache's own limit is
/// usually lower.
pub const MAX_UNPACKED: u64 = 32 << 30;
/// How many times larger than the archive its contents may be, above [`RATIO_FLOOR`]. Blank
/// space compresses well, but not this well.
pub const MAX_RATIO: u64 = 2000;
/// Below this many unpacked bytes the ratio is not checked: a small file may be mostly padding.
pub const RATIO_FLOOR: u64 = 1 << 30;
/// The longest name an entry may have, in bytes.
pub const MAX_NAME_LEN: usize = 1024;
/// The most memory a compressed file may ask for to decode its window or dictionary.
pub const MAX_DICTIONARY: u64 = 2 << 30;
/// How many parts a split archive may have.
pub const MAX_VOLUMES: u32 = 64;
/// How large the parts of a split archive may be together.
pub const MAX_VOLUMES_BYTES: u64 = 8 << 30;
/// How many pages one comic lists. Sorting is the slowest part of opening a comic, and an
/// archive can hold millions of (empty) entries.
pub const MAX_COMIC_PAGES: usize = 50_000;
/// The largest page unpacked to the cache folder.
pub const MAX_UNPACK_PAGE: u64 = 256 << 20;
/// The largest page answered by [`ZipComic::read_page`] and [`unpacked_page_bytes`]. The module
/// that serves pages caps its answers here; bigger pages are refused with
/// [`Error::PageTooBig`].
pub const MAX_PAGE_ANSWER: u64 = 16 << 20;
/// How many pages are unpacked per request. Reading a solid archive means reading from its
/// start, so it is worth doing a few at once.
pub const READ_AHEAD: usize = 12;
/// How much unpacked comic the cache keeps. Anything older goes first.
pub const MAX_COMIC_CACHE: u64 = 4 << 30;
/// How long one unpack may take before the child is killed.
pub const UNPACK_TIMEOUT: Duration = Duration::from_secs(5 * 60);
/// How long listing one archive may take when only its start is read ([`SCAN_BUDGET`]).
pub const LIST_TIMEOUT: Duration = Duration::from_secs(60);
/// How long listing a whole archive may take: a whole `.tar.gz`, on the slowest hardware.
pub const FULL_LIST_TIMEOUT: Duration = Duration::from_secs(10 * 60);
/// The most memory a child may use, in MiB: enough for a 7z made with the largest settings.
pub const WORKER_MEMORY_MB: u64 = 4096;
/// How much of a compressed TAR a scan reads through before giving a partial answer.
pub const SCAN_BUDGET: u64 = 64 << 20;
/// How many DjVu pages are drawn or counted at once, for everyone who can open the
/// book.
pub const DRAWS_AT_ONCE: usize = 2;
