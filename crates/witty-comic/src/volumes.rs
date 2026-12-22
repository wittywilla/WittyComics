// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! A split 7-Zip archive (`name.7z.001`, `.002`, ...) read as one file. The parts are plain
//! slices of the archive, so they are joined end to end.

use crate::error::{Error, Result};
use crate::kind::volume_number;
use crate::{MAX_VOLUMES, MAX_VOLUMES_BYTES};
use std::fs::File;
use std::io::{self, Read, Seek, SeekFrom};
use std::path::Path;

/// The parts of one archive, in order.
#[derive(Debug)]
pub(crate) struct Joined {
    /// Each part, and where it starts in the whole.
    parts: Vec<(File, u64)>,
    len: u64,
    at: u64,
}

impl Joined {
    /// Opens the archive at `p`: the file itself, or, when its name says it is the first part of
    /// a split one, it and the parts beside it. A part that isn't there is
    /// [`Error::MissingPart`].
    pub fn open(p: &Path) -> Result<Joined> {
        let name = p.file_name().and_then(|n| n.to_str()).unwrap_or_default();
        let split = volume_number(name);
        let mut joined = Joined { parts: Vec::new(), len: 0, at: 0 };
        joined.add(File::open(p)?)?;
        let Some((stem, first)) = split else { return Ok(joined) };
        if first != 1 {
            return Err(Error::MissingPart);
        }
        let width = name.len() - stem.len() - 1;
        for n in 2.. {
            let next = p.with_file_name(format!("{stem}.{n:0width$}"));
            if !next.is_file() {
                break;
            }
            if n > MAX_VOLUMES {
                return Err(Error::TooMany);
            }
            joined.add(File::open(next)?)?;
        }
        joined.whole()?;
        Ok(joined)
    }

    fn add(&mut self, f: File) -> Result<()> {
        let len = f.metadata()?.len();
        let start = self.len;
        self.len = self.len.saturating_add(len);
        if !self.parts.is_empty() && self.len > MAX_VOLUMES_BYTES {
            return Err(Error::TooBig);
        }
        self.parts.push((f, start));
        Ok(())
    }

    /// The length of the whole.
    pub fn len(&self) -> u64 {
        self.len
    }

    /// The signature header says where the archive ends: short of that, a part is missing.
    fn whole(&mut self) -> Result<()> {
        let mut head = [0u8; 32];
        self.seek(SeekFrom::Start(0))?;
        if self.len < head.len() as u64 {
            return Err(Error::MissingPart);
        }
        self.read_exact(&mut head)?;
        self.seek(SeekFrom::Start(0))?;
        let field = |at: usize| {
            let mut b = [0u8; 8];
            b.copy_from_slice(&head[at..at + 8]);
            u64::from_le_bytes(b)
        };
        if field(12).saturating_add(field(20)).saturating_add(head.len() as u64) > self.len {
            return Err(Error::MissingPart);
        }
        Ok(())
    }
}

impl Read for Joined {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        if self.at >= self.len || buf.is_empty() {
            return Ok(0);
        }
        // The last part that starts at or before this place; empty parts are passed over.
        let i = self.parts.partition_point(|(_, start)| *start <= self.at) - 1;
        let end = self.parts.get(i + 1).map_or(self.len, |(_, start)| *start);
        let (file, start) = &mut self.parts[i];
        let most = (end - self.at).min(buf.len() as u64) as usize;
        file.seek(SeekFrom::Start(self.at - *start))?;
        let n = file.read(&mut buf[..most])?;
        if n == 0 {
            return Err(io::ErrorKind::UnexpectedEof.into()); // the part shrank while it was read
        }
        self.at += n as u64;
        Ok(n)
    }
}

impl Seek for Joined {
    fn seek(&mut self, to: SeekFrom) -> io::Result<u64> {
        let at = match to {
            SeekFrom::Start(n) => Some(n),
            SeekFrom::End(n) => self.len.checked_add_signed(n),
            SeekFrom::Current(n) => self.at.checked_add_signed(n),
        };
        self.at = at.ok_or(io::ErrorKind::InvalidInput)?;
        Ok(self.at)
    }
}
