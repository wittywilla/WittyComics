// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

use sha1::{Digest, Sha1};
use std::fs;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

/// The folder a comic's unpacked pages go in: named for a hash of `key`, which names the book
/// and must change when the book does (its identity, size and modification time, say).
pub fn comic_dir(cache_root: &Path, key: &str) -> PathBuf {
    let h = Sha1::digest(key.as_bytes());
    let hex: String = h.iter().take(10).map(|b| format!("{b:02x}")).collect();
    cache_root.join("comics").join(hex)
}

/// Removes the oldest folders or files until a cache holds no more than `limit`. With a prefix,
/// only the files and folders whose names start with it count. What is removed is made again if
/// it's asked for.
pub fn trim_cache(root: &Path, prefix: &str, limit: u64) {
    let Ok(entries) = fs::read_dir(root) else { return };
    let mut items: Vec<(PathBuf, u64, SystemTime)> = Vec::new();
    let mut total = 0u64;
    for e in entries.flatten() {
        if !e.file_name().to_string_lossy().starts_with(prefix) {
            continue;
        }
        let path = e.path();
        let Ok(meta) = e.metadata() else { continue };
        let mut size = meta.len();
        if meta.is_dir() {
            size = 0;
            if let Ok(inner) = fs::read_dir(&path) {
                size = inner.flatten().filter_map(|f| f.metadata().ok()).map(|m| m.len()).sum();
            }
        }
        items.push((path, size, meta.modified().unwrap_or(SystemTime::UNIX_EPOCH)));
        total += size;
    }
    if total <= limit {
        return;
    }
    items.sort_by_key(|i| i.2);
    for (path, size, _) in items {
        if total <= limit {
            return;
        }
        let gone = if path.is_dir() { fs::remove_dir_all(&path).is_ok() } else { fs::remove_file(&path).is_ok() };
        if gone {
            total -= size;
        }
    }
}
