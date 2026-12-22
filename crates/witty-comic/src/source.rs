// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

use crate::error::{Error, Result};
use std::fs::File;
use std::io::{self, Read, Seek, SeekFrom};
use std::path::Path;
use std::sync::Arc;

/// Where a comic's bytes come from, read at any place without a cursor. Callers may be reading
/// over a network in pieces of a few MiB, so [`read_at`](RandomAccess::read_at) may return
/// fewer bytes than asked (and zero only at the end).
pub trait RandomAccess {
    /// The length in bytes.
    fn len(&self) -> io::Result<u64>;
    /// Reads up to `buf.len()` bytes starting at `offset`. Fewer may come back; zero means
    /// `offset` is at or past the end.
    fn read_at(&self, offset: u64, buf: &mut [u8]) -> io::Result<usize>;
    /// Whether the source holds nothing.
    fn is_empty(&self) -> io::Result<bool> {
        Ok(self.len()? == 0)
    }
}

impl RandomAccess for File {
    fn len(&self) -> io::Result<u64> {
        Ok(self.metadata()?.len())
    }
    #[cfg(unix)]
    fn read_at(&self, offset: u64, buf: &mut [u8]) -> io::Result<usize> {
        std::os::unix::fs::FileExt::read_at(self, buf, offset)
    }
    #[cfg(windows)]
    fn read_at(&self, offset: u64, buf: &mut [u8]) -> io::Result<usize> {
        std::os::windows::fs::FileExt::seek_read(self, buf, offset)
    }
}

impl RandomAccess for [u8] {
    fn len(&self) -> io::Result<u64> {
        Ok(<[u8]>::len(self) as u64)
    }
    fn read_at(&self, offset: u64, buf: &mut [u8]) -> io::Result<usize> {
        let Ok(start) = usize::try_from(offset) else { return Ok(0) };
        if start >= <[u8]>::len(self) {
            return Ok(0);
        }
        let n = buf.len().min(<[u8]>::len(self) - start);
        buf[..n].copy_from_slice(&self[start..start + n]);
        Ok(n)
    }
}

impl RandomAccess for Vec<u8> {
    fn len(&self) -> io::Result<u64> {
        Ok(Vec::len(self) as u64)
    }
    fn read_at(&self, offset: u64, buf: &mut [u8]) -> io::Result<usize> {
        self.as_slice().read_at(offset, buf)
    }
}

impl<T: RandomAccess + ?Sized> RandomAccess for &T {
    fn len(&self) -> io::Result<u64> {
        (**self).len()
    }
    fn read_at(&self, offset: u64, buf: &mut [u8]) -> io::Result<usize> {
        (**self).read_at(offset, buf)
    }
}

impl<T: RandomAccess + ?Sized> RandomAccess for Box<T> {
    fn len(&self) -> io::Result<u64> {
        (**self).len()
    }
    fn read_at(&self, offset: u64, buf: &mut [u8]) -> io::Result<usize> {
        (**self).read_at(offset, buf)
    }
}

impl<T: RandomAccess + ?Sized> RandomAccess for Arc<T> {
    fn len(&self) -> io::Result<u64> {
        (**self).len()
    }
    fn read_at(&self, offset: u64, buf: &mut [u8]) -> io::Result<usize> {
        (**self).read_at(offset, buf)
    }
}

/// Fills `buf` from `offset`, asking again after a short read. Fails with
/// [`io::ErrorKind::UnexpectedEof`] if the source ends first.
pub fn read_exact_at<S: RandomAccess + ?Sized>(src: &S, mut offset: u64, mut buf: &mut [u8]) -> io::Result<()> {
    while !buf.is_empty() {
        match src.read_at(offset, buf) {
            Ok(0) => return Err(io::ErrorKind::UnexpectedEof.into()),
            Ok(n) => {
                offset += n as u64;
                buf = &mut buf[n..];
            }
            Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
            Err(e) => return Err(e),
        }
    }
    Ok(())
}

/// How much a first read ahead takes.
const MIN_READ_AHEAD: usize = 64 << 10;
/// The most one read ahead takes, which is what a ranged read of the host may hold.
const MAX_READ_AHEAD: usize = 4 << 20;

/// A [`Read`] + [`Seek`] view of a [`RandomAccess`] source that reads ahead: a read that
/// continues the last one takes twice as much as the last (up to 4 MiB), anything else starts
/// small again. A ZIP's directory is read in a handful of calls, and a page in one or two.
pub struct Cursor<S> {
    src: S,
    len: u64,
    pos: u64,
    buf: Vec<u8>,
    buf_start: u64,
    ahead: usize,
    calls: u64,
}

impl<S: RandomAccess> Cursor<S> {
    /// Wraps a source.
    pub fn new(src: S) -> io::Result<Self> {
        let len = src.len()?;
        Ok(Cursor { src, len, pos: 0, buf: Vec::new(), buf_start: 0, ahead: MIN_READ_AHEAD, calls: 0 })
    }

    /// How many times the source was asked for bytes.
    pub fn calls(&self) -> u64 {
        self.calls
    }

    /// The source back.
    pub fn into_inner(self) -> S {
        self.src
    }

    fn fill(&mut self, want: usize) -> io::Result<()> {
        let continues = self.pos == self.buf_start + self.buf.len() as u64 && !self.buf.is_empty();
        self.ahead = if continues { (self.ahead * 2).min(MAX_READ_AHEAD) } else { MIN_READ_AHEAD };
        let size = want.max(self.ahead).min(MAX_READ_AHEAD.max(want));
        let size = (size as u64).min(self.len - self.pos) as usize;
        self.buf.clear();
        self.buf.resize(size, 0);
        self.buf_start = self.pos;
        let mut got = 0;
        while got < size {
            self.calls += 1;
            let n = match self.src.read_at(self.pos + got as u64, &mut self.buf[got..]) {
                Ok(n) => n,
                Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
                Err(e) => {
                    self.buf.clear();
                    return Err(e);
                }
            };
            if n == 0 {
                break;
            }
            got += n;
        }
        self.buf.truncate(got);
        Ok(())
    }
}

impl<S: RandomAccess> Read for Cursor<S> {
    fn read(&mut self, out: &mut [u8]) -> io::Result<usize> {
        if out.is_empty() || self.pos >= self.len {
            return Ok(0);
        }
        let in_buf = self.pos >= self.buf_start && self.pos < self.buf_start + self.buf.len() as u64;
        if !in_buf {
            self.fill(out.len())?;
            if self.buf.is_empty() {
                return Ok(0);
            }
        }
        let at = (self.pos - self.buf_start) as usize;
        let n = out.len().min(self.buf.len() - at);
        out[..n].copy_from_slice(&self.buf[at..at + n]);
        self.pos += n as u64;
        Ok(n)
    }
}

impl<S: RandomAccess> Seek for Cursor<S> {
    fn seek(&mut self, from: SeekFrom) -> io::Result<u64> {
        let to = match from {
            SeekFrom::Start(n) => Some(n),
            SeekFrom::End(d) => self.len.checked_add_signed(d),
            SeekFrom::Current(d) => self.pos.checked_add_signed(d),
        };
        match to {
            Some(p) => {
                self.pos = p;
                Ok(p)
            }
            None => Err(io::Error::new(io::ErrorKind::InvalidInput, "seek before the start")),
        }
    }
}

/// Copies a source to a file, in reads of at most 4 MiB, for the formats that can only be read
/// from a file ([`list_path`](crate::list_path), [`unpack_path`](crate::unpack_path)). The file
/// is written under a temporary name and renamed when whole. `max` refuses sources longer than
/// it with [`Error::TooBig`].
pub fn spool<S: RandomAccess + ?Sized>(src: &S, dest: &Path, max: u64) -> Result<()> {
    use std::io::Write;
    let len = src.len()?;
    if len > max {
        return Err(Error::TooBig);
    }
    let tmp = dest.with_extension("part");
    let mut f = File::create(&tmp)?;
    let mut buf = vec![0u8; MAX_READ_AHEAD];
    let mut at = 0u64;
    let result = (|| -> Result<()> {
        while at < len {
            let want = buf.len().min((len - at) as usize);
            let n = src.read_at(at, &mut buf[..want])?;
            if n == 0 {
                return Err(Error::Damaged);
            }
            f.write_all(&buf[..n])?;
            at += n as u64;
        }
        f.sync_all()?;
        Ok(())
    })();
    drop(f);
    if let Err(e) = result {
        let _ = std::fs::remove_file(&tmp);
        return Err(e);
    }
    std::fs::rename(&tmp, dest)?;
    Ok(())
}
