// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Where a comic's bytes come from: the host's `readItemFile`, in ranges of at most 4 MiB a call,
//! as the person who is reading (or as the module, for a scan). [`Remote`] makes one file a
//! [`RandomAccess`] source for the comic crate, which reads synchronously, so it is used only from
//! blocking threads.

use crate::model::Fail;
use std::future::Future;
use std::io;
use std::path::PathBuf;
use std::pin::Pin;
use std::sync::Arc;
use tokio::runtime::Handle;
use witty::{
    HostClient,
    host::{GetItemParams, ReadItemFileParams},
    web::{HeaderMap, header},
};

/// A future the host's answers come in, so the host can be a stand-in in tests.
pub type Fut<'a, T> = Pin<Box<dyn Future<Output = T> + Send + 'a>>;

/// The most one ranged read of the host holds.
pub const MAX_READ: u64 = 4 << 20;

/// One file of an item.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FileRef {
    /// Its number among the item's files.
    pub index: i64,
    /// Its size in bytes.
    pub size: u64,
    /// Its name, as the host gives it (it may hold the folders it is in).
    pub name: String,
    /// Its path relative to the item's folder.
    pub path: String,
}

/// What the module asks of the server, as whoever the call acts for.
pub trait Hosting: Send + Sync + 'static {
    /// The files of an item. The server answers 404 for an item the person may not see.
    fn files<'a>(&'a self, item: &'a str) -> Fut<'a, Result<Vec<FileRef>, Fail>>;

    /// Up to `len` (at most [`MAX_READ`]) bytes of one of an item's files from `start`, fewer at
    /// its end.
    fn read<'a>(&'a self, item: &'a str, index: i64, start: u64, len: u64) -> Fut<'a, Result<Vec<u8>, Fail>>;

    /// The host's tools the module may start, by name (`ddjvu`) and path. Empty when it has none or
    /// won't say.
    fn tools(&self) -> Fut<'_, Vec<(String, PathBuf)>>;
}

/// The server, over a handler's [`witty::Cx`].
pub struct ClientHost {
    client: HostClient,
}

impl ClientHost {
    /// Acts as the person the call is for.
    pub fn person(cx: &witty::Cx) -> Arc<dyn Hosting> {
        Arc::new(ClientHost { client: cx.host().clone() })
    }

    /// Acts as the module itself: a scan, with nobody asking.
    pub fn module(cx: &witty::Cx) -> Arc<dyn Hosting> {
        Arc::new(ClientHost { client: cx.host_as_module().clone() })
    }
}

impl Hosting for ClientHost {
    fn files<'a>(&'a self, item: &'a str) -> Fut<'a, Result<Vec<FileRef>, Fail>> {
        Box::pin(async move {
            let it = self.client.get_item(item, &GetItemParams::default()).await.map_err(|p| Fail::from_host(&p))?;
            Ok(it
                .files
                .into_iter()
                .map(|f| FileRef { index: f.index, size: f.size.max(0) as u64, name: f.name, path: f.path })
                .collect())
        })
    }

    fn read<'a>(&'a self, item: &'a str, index: i64, start: u64, len: u64) -> Fut<'a, Result<Vec<u8>, Fail>> {
        Box::pin(async move {
            use http_body_util::BodyExt;
            let len = len.min(MAX_READ);
            if len == 0 {
                return Ok(vec![]);
            }
            let mut h = HeaderMap::new();
            let range = format!("bytes={start}-{}", start + len - 1);
            h.insert(header::RANGE, range.parse().map_err(Fail::failed)?);
            let resp = match self.client.read_item_file(item, index, &ReadItemFileParams::default(), h).await {
                Ok(r) => r,
                // At or past the end, or an empty file: nothing to give.
                Err(p) if p.status == 416 => return Ok(vec![]),
                Err(p) => return Err(Fail::from_host(&p)),
            };
            // A host that doesn't honour the range answers the whole file: it is read up to what
            // was asked, which is slow for a late part but right.
            let skip = if resp.status().as_u16() == 206 { 0 } else { start };
            let (mut seen, mut out) = (0u64, Vec::with_capacity(len as usize));
            let mut body = resp.into_body();
            while let Some(frame) = body.frame().await {
                let Ok(data) = frame.map_err(Fail::failed)?.into_data() else { continue };
                let before = seen;
                seen += data.len() as u64;
                if seen > skip {
                    let from = skip.saturating_sub(before) as usize;
                    let room = (len as usize).saturating_sub(out.len());
                    out.extend_from_slice(&data[from..data.len().min(from + room)]);
                }
                if out.len() as u64 >= len {
                    break;
                }
            }
            Ok(out)
        })
    }

    fn tools(&self) -> Fut<'_, Vec<(String, PathBuf)>> {
        Box::pin(async move {
            match self.client.list_tools().await {
                Ok(t) => t.tools.into_iter().map(|t| (t.name, PathBuf::from(t.path))).collect(),
                Err(_) => Vec::new(),
            }
        })
    }
}

/// One file of an item as a [`witty_comic::RandomAccess`] source. Its reads wait for the host, so
/// it must be used from a blocking thread (`spawn_blocking`), never from the runtime's own.
pub struct Remote {
    host: Arc<dyn Hosting>,
    item: String,
    index: i64,
    size: u64,
    rt: Handle,
}

impl Remote {
    /// A source for a file of an item, read on the runtime that is running now.
    pub fn new(host: Arc<dyn Hosting>, item: &str, file: &FileRef) -> Self {
        Remote { host, item: item.to_string(), index: file.index, size: file.size, rt: Handle::current() }
    }
}

impl witty_comic::RandomAccess for Remote {
    fn len(&self) -> io::Result<u64> {
        Ok(self.size)
    }

    fn read_at(&self, offset: u64, buf: &mut [u8]) -> io::Result<usize> {
        if offset >= self.size || buf.is_empty() {
            return Ok(0);
        }
        let want = (buf.len() as u64).min(MAX_READ).min(self.size - offset);
        let got = self
            .rt
            .block_on(self.host.read(&self.item, self.index, offset, want))
            .map_err(|_| io::Error::from(witty_comic::Error::Unavailable))?;
        let n = got.len().min(buf.len());
        buf[..n].copy_from_slice(&got[..n]);
        Ok(n)
    }
}
