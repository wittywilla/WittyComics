// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

use std::fmt;
use std::io;

/// Why a comic or a page can't be used. Every kind has a stable [`code`](Error::code) that
/// crosses the pipe from the child process. Messages never hold a path or a file name.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum Error {
    /// A password protects the archive.
    Encrypted,
    /// The archive tries to put files outside its own folder.
    Unsafe,
    /// The archive unpacks to far more than it should.
    TooBig,
    /// The archive holds too many files.
    TooMany,
    /// The archive is damaged or isn't the kind of file its name says.
    Damaged,
    /// A part of a split archive isn't there.
    MissingPart,
    /// The archive uses a kind of compression this crate can't read.
    Method,
    /// There isn't enough free disk space to unpack.
    NoSpace,
    /// The archive couldn't be read (it is missing, or can't be opened, or the child couldn't
    /// start).
    Unavailable,
    /// The child process stopped before it answered: most likely a busy machine, or a decoder
    /// that asked for more memory than it may have. Counts as damage ([`Error::code`] says
    /// `damaged`) but is worth asking about again ([`Error::transient`]).
    WorkerGone,
    /// The work took longer than its limit and was stopped.
    TimedOut,
    /// Whoever was waiting for the work stopped waiting.
    Cancelled,
    /// There is no such page.
    NoSuchPage,
    /// A page is larger than [`MAX_PAGE_ANSWER`](crate::MAX_PAGE_ANSWER) (or, on disk, than
    /// [`MAX_UNPACK_PAGE`](crate::MAX_UNPACK_PAGE)).
    PageTooBig,
    /// A page isn't a picture of a kind that is shown as it is: JPEG, PNG, GIF, WebP, AVIF or
    /// BMP.
    Picture,
    /// A DjVu book needs the DjVuLibre tools, and they aren't there.
    NeedsDjVu,
}

/// The result of reading a comic.
pub type Result<T> = std::result::Result<T, Error>;

impl Error {
    /// A short stable word for this error, the same on both sides of the child's pipe.
    pub fn code(self) -> &'static str {
        match self {
            Error::Encrypted => "encrypted",
            Error::Unsafe => "unsafe",
            Error::TooBig => "toobig",
            Error::TooMany => "toomany",
            Error::Damaged | Error::WorkerGone => "damaged",
            Error::MissingPart => "missingpart",
            Error::Method => "method",
            Error::NoSpace => "nospace",
            Error::Unavailable => "unavailable",
            Error::TimedOut => "timeout",
            Error::Cancelled => "cancelled",
            Error::NoSuchPage => "nopage",
            Error::PageTooBig => "pagetoobig",
            Error::Picture => "picture",
            Error::NeedsDjVu => "needsdjvu",
        }
    }

    /// The error a code stands for. Unknown words are [`Error::Unavailable`]: what comes from
    /// a child is never trusted.
    pub fn from_code(code: &str) -> Error {
        const ALL: [Error; 15] = [
            Error::Encrypted,
            Error::Unsafe,
            Error::TooBig,
            Error::TooMany,
            Error::Damaged,
            Error::MissingPart,
            Error::Method,
            Error::NoSpace,
            Error::Unavailable,
            Error::TimedOut,
            Error::Cancelled,
            Error::NoSuchPage,
            Error::PageTooBig,
            Error::Picture,
            Error::NeedsDjVu,
        ];
        ALL.into_iter().find(|e| e.code() == code).unwrap_or(Error::Unavailable)
    }

    /// Whether the error says nothing lasting about the archive, so asking again later is
    /// worth it.
    pub fn transient(self) -> bool {
        matches!(self, Error::WorkerGone | Error::Unavailable | Error::TimedOut | Error::Cancelled | Error::NoSpace)
    }

    /// Turns an I/O error into one of ours. Its own words mean nothing to the owner and may
    /// quote the hostile file, so they are dropped.
    pub fn from_io(e: &io::Error) -> Error {
        match e.kind() {
            io::ErrorKind::StorageFull => Error::NoSpace,
            io::ErrorKind::PermissionDenied | io::ErrorKind::NotFound => Error::Unavailable,
            io::ErrorKind::TimedOut => Error::TimedOut,
            _ => Error::Damaged,
        }
    }
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Error::Encrypted => "This archive is protected by a password, and passworded archives aren't opened.",
            Error::Unsafe => "This archive tries to put files outside its own folder, so it was refused.",
            Error::TooBig => "This archive unpacks to far more than it should, so it was refused.",
            Error::TooMany => "This archive holds too many files to be read, so it was refused.",
            Error::Damaged => "This archive is damaged or isn't the kind of file its name says.",
            Error::WorkerGone => "This archive is damaged or isn't the kind of file its name says (its reader stopped).",
            Error::MissingPart => "A part of this split archive is missing, so it can't be opened.",
            Error::Method => "This archive uses a kind of compression that can't be read here.",
            Error::NoSpace => "There isn't enough free disk space to unpack this.",
            Error::Unavailable => "This archive couldn't be read.",
            Error::TimedOut => "Reading this took too long and was stopped.",
            Error::Cancelled => "Reading this was cancelled.",
            Error::NoSuchPage => "There is no such page.",
            Error::PageTooBig => "This page is too large to be shown.",
            Error::Picture => "This page is not a picture that can be shown as it is.",
            Error::NeedsDjVu => "DjVu books need the DjVuLibre tools (ddjvu).",
        })
    }
}

impl std::error::Error for Error {}

impl From<io::Error> for Error {
    fn from(e: io::Error) -> Error {
        // A decoder's own error travels inside an io::Error: ours come out unchanged.
        if let Some(inner) = e.get_ref().and_then(|i| i.downcast_ref::<Error>()) {
            return *inner;
        }
        Error::from_io(&e)
    }
}

impl From<Error> for io::Error {
    fn from(e: Error) -> io::Error {
        io::Error::other(e)
    }
}
