// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! The module's data folder and the database in it: opened when something first needs it, flushed
//! for a backup, closed for an uninstall, and what the server's events do to it.

use crate::model::Fail;
use crate::store::Db;
use serde_json::Value;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

enum Slot {
    /// Not opened yet, or let go of.
    Closed,
    /// Open.
    Open(Arc<Db>),
    /// Writes were stopped for good: the process is about to.
    Quiet,
}

/// The module's folder and its database.
pub struct State {
    dir: Option<PathBuf>,
    slot: Mutex<Slot>,
}

impl State {
    /// For the folder the host gave (`WITTY_DATA`), if it did.
    pub fn new(dir: Option<PathBuf>) -> Self {
        Self { dir, slot: Mutex::new(Slot::Closed) }
    }

    /// A state around a database that is already open, for tests.
    pub fn with(db: Db) -> Self {
        Self { dir: None, slot: Mutex::new(Slot::Open(Arc::new(db))) }
    }

    /// The data folder, if there is one.
    pub fn dir(&self) -> Option<&std::path::Path> {
        self.dir.as_deref()
    }

    fn slot(&self) -> std::sync::MutexGuard<'_, Slot> {
        self.slot.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    /// The database, opened the first time something needs it.
    pub fn db(&self) -> Result<Arc<Db>, Fail> {
        let mut slot = self.slot();
        match &*slot {
            Slot::Open(db) => return Ok(db.clone()),
            Slot::Quiet => return Err(Fail::new(503, "COMICS503", "WittyComics can't reach its data right now")),
            Slot::Closed => {}
        }
        let opened = match &self.dir {
            Some(d) => Db::open(d),
            None => Err(crate::store::Error::NoFolder),
        };
        match opened {
            Ok(db) => {
                let db = Arc::new(db);
                *slot = Slot::Open(db.clone());
                Ok(db)
            }
            Err(e) => {
                tracing::error!(cat = "library", "WittyComics can't open its own database: {e}");
                Err(Fail::new(503, "COMICS503", "WittyComics can't reach its data right now"))
            }
        }
    }

    /// A backup is about to copy the folder: what the log holds goes into the file.
    pub fn flush(&self) -> Result<(), Fail> {
        let open = match &*self.slot() {
            Slot::Open(db) => Some(db.clone()),
            _ => None,
        };
        open.map_or(Ok(()), |db| db.flush().map_err(Fail::failed))
    }

    /// Finishes writing and takes no more.
    pub fn quiesce(&self) -> Result<(), Fail> {
        let result = self.flush();
        *self.slot() = Slot::Quiet;
        result
    }

    /// The folder was restored from a backup: the next call opens what is there now.
    pub fn restore(&self) {
        *self.slot() = Slot::Closed;
    }

    /// The module is being removed: its folder goes unless the person keeps it.
    pub fn uninstall(&self, remove_data: bool) -> std::io::Result<()> {
        if !remove_data {
            return Ok(());
        }
        *self.slot() = Slot::Quiet;
        match &self.dir {
            Some(d) => match std::fs::remove_dir_all(d) {
                Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e),
                _ => Ok(()),
            },
            None => Ok(()),
        }
    }

    /// An event of the server's: an account that goes takes what it kept with it, and so does an
    /// item removed from its library.
    pub fn heard(&self, kind: &str, data: &Value) -> Result<(), Fail> {
        if kind == witty::events::USER_DELETED
            && let Some(user) = data.get("user").and_then(Value::as_str).filter(|u| !u.is_empty())
        {
            self.db()?.forget_user(user)?;
            tracing::info!(cat = "library", "the annotations and settings of the removed account {user} were removed too");
        }
        if kind == witty::events::LIBRARY_ITEM_REMOVED
            && let Some(item) = data.get("item").and_then(Value::as_str).filter(|i| !i.is_empty())
        {
            self.db()?.forget_item(item)?;
        }
        Ok(())
    }
}
