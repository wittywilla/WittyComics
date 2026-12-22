// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! The reader's database: a SQLite file in a folder the caller names (`db/comics.db`; the format
//! is in docs/DATA.md). It holds what each person keeps for a comic (annotations), the reader settings
//! of each person (choices per comic, in one small document), and which comics got their poster
//! from this module. People and items are the server's ids, as they are.

use crate::places::Place;
use rusqlite::{Connection, OptionalExtension, params};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::path::Path;
use std::sync::Mutex;
use witty_ink::notes::{MOST_AROUND, MOST_QUOTE, MOST_WORDS, clip};

/// The database's folder in the module's data folder, which a backup includes.
pub const FOLDER: &str = "db";
/// The database's name in it.
pub const FILE: &str = "comics.db";
/// The most annotations one person may have in one comic (more is a runaway client, and keeps the table small).
pub const MAX_ANNOTATIONS: i64 = 20_000;
/// The most an annotation's `data` (ink) may be, written out.
pub const MAX_INK: usize = 256 << 10;
/// The most a person's reader settings may be, written out.
pub const MAX_SETTINGS: usize = 16 << 10;

/// What went wrong.
#[derive(Debug)]
pub enum Error {
    /// No such annotation, or not this person's.
    NotFound,
    /// The person has as many annotations in this comic as they may.
    TooMany,
    /// The database said no.
    Db(rusqlite::Error),
    /// The folder couldn't be made.
    Io(std::io::Error),
    /// There is no data folder.
    NoFolder,
}

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::NotFound => f.write_str("not found"),
            Self::TooMany => f.write_str("too many annotations"),
            Self::Db(e) => e.fmt(f),
            Self::Io(e) => e.fmt(f),
            Self::NoFolder => f.write_str("no data folder (WITTY_DATA): WittyComics needs the data permission"),
        }
    }
}

impl std::error::Error for Error {}

impl From<rusqlite::Error> for Error {
    fn from(e: rusqlite::Error) -> Self {
        Self::Db(e)
    }
}

/// The places' table.
const PLACES: &str = "CREATE TABLE IF NOT EXISTS places (
	   user_id TEXT NOT NULL,
	   item_id TEXT NOT NULL,
	   position REAL NOT NULL DEFAULT 0,
	   total REAL NOT NULL DEFAULT 0,
	   done INTEGER NOT NULL DEFAULT 0,
	   at INTEGER NOT NULL,
	   PRIMARY KEY (user_id, item_id)) WITHOUT ROWID;
	 CREATE INDEX IF NOT EXISTS places_item ON places(item_id);";

/// Why an annotation isn't taken.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Refused {
    /// It isn't one: what is wrong.
    Bad(String),
    /// Its data is larger than it may be.
    TooLarge(String),
}

const MIGRATIONS: &[&str] = &[
    "CREATE TABLE IF NOT EXISTS annotations (
	   id INTEGER PRIMARY KEY AUTOINCREMENT,
	   user_id TEXT NOT NULL,
	   item_id TEXT NOT NULL,
	   kind TEXT NOT NULL,
	   chapter INTEGER NOT NULL DEFAULT 0,
	   pos REAL NOT NULL DEFAULT 0,
	   quote TEXT NOT NULL DEFAULT '',
	   prefix TEXT NOT NULL DEFAULT '',
	   suffix TEXT NOT NULL DEFAULT '',
	   color TEXT NOT NULL DEFAULT '',
	   note TEXT NOT NULL DEFAULT '',
	   data TEXT,
	   created INTEGER NOT NULL);
	 CREATE INDEX IF NOT EXISTS annotations_book ON annotations(user_id, item_id, chapter, pos);
	 CREATE INDEX IF NOT EXISTS annotations_item ON annotations(item_id);
	 CREATE TABLE IF NOT EXISTS reader_settings (
	   user_id TEXT PRIMARY KEY,
	   json TEXT NOT NULL);
	 CREATE TABLE IF NOT EXISTS posters (
	   item_id TEXT PRIMARY KEY,
	   key TEXT NOT NULL);",
    PLACES,
];

/// An annotation as the reader's kit has it (WittyInk's `Ann`).
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Annotation {
    /// Its number, made here.
    pub id: i64,
    /// `bookmark`, `highlight` or `ink`.
    pub kind: String,
    /// The page of a comic.
    pub chapter: i64,
    /// How far into it, as a fraction.
    pub pos: f64,
    /// The text it quotes.
    pub quote: String,
    /// The text before it.
    pub prefix: String,
    /// The text after it.
    pub suffix: String,
    /// Its colour.
    pub color: String,
    /// The person's note.
    pub note: String,
    /// Ink, as the kit writes it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub data: Option<String>,
    /// When it was made, in Unix seconds.
    pub created: i64,
}

/// What a person sends to add one.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct NewAnnotation {
    /// `bookmark`, `highlight` or `ink`.
    pub kind: String,
    /// The page.
    pub chapter: i64,
    /// How far into it.
    pub pos: f64,
    /// Quoted text.
    pub quote: String,
    /// Text before.
    pub prefix: String,
    /// Text after.
    pub suffix: String,
    /// Colour.
    pub color: String,
    /// Note.
    pub note: String,
    /// Ink.
    pub data: Option<String>,
}

/// What a person sends to change one: what is there is what changes.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct AnnotationPatch {
    /// The page.
    pub chapter: Option<i64>,
    /// How far into it.
    pub pos: Option<f64>,
    /// Quoted text.
    pub quote: Option<String>,
    /// Text before.
    pub prefix: Option<String>,
    /// Text after.
    pub suffix: Option<String>,
    /// Colour.
    pub color: Option<String>,
    /// Note.
    pub note: Option<String>,
    /// Ink.
    pub data: Option<String>,
}

fn too_long(s: &str, most: usize) -> bool {
    s.len() > most
}

impl NewAnnotation {
    /// Whether it can be kept, or what is wrong with it.
    pub fn check(&self) -> Result<(), Refused> {
        if !matches!(self.kind.as_str(), "bookmark" | "highlight" | "ink") {
            return Err(Refused::Bad("kind is bookmark, highlight or ink".into()));
        }
        let patch = AnnotationPatch {
            chapter: Some(self.chapter),
            pos: Some(self.pos),
            quote: Some(self.quote.clone()),
            prefix: Some(self.prefix.clone()),
            suffix: Some(self.suffix.clone()),
            color: Some(self.color.clone()),
            note: Some(self.note.clone()),
            data: self.data.clone(),
        };
        patch.check()
    }
}

impl AnnotationPatch {
    /// Whether it can be kept, or what is wrong with it.
    pub fn check(&self) -> Result<(), Refused> {
        if self.pos.is_some_and(|p| !p.is_finite()) || self.chapter.is_some_and(|c| c < 0) {
            return Err(Refused::Bad("chapter and pos are numbers, and the page isn't below 0".into()));
        }
        if self.color.as_deref().is_some_and(|s| too_long(s, 32)) {
            return Err(Refused::Bad("color is at most 32 bytes".into()));
        }
        if self.data.as_deref().is_some_and(|d| too_long(d, MAX_INK)) {
            return Err(Refused::TooLarge(format!("an annotation's data is at most {} KB", MAX_INK >> 10)));
        }
        Ok(())
    }
}

fn annotation(r: &rusqlite::Row) -> rusqlite::Result<Annotation> {
    Ok(Annotation {
        id: r.get(0)?,
        kind: r.get(1)?,
        chapter: r.get(2)?,
        pos: r.get(3)?,
        quote: r.get(4)?,
        prefix: r.get(5)?,
        suffix: r.get(6)?,
        color: r.get(7)?,
        note: r.get(8)?,
        data: r.get(9)?,
        created: r.get(10)?,
    })
}

const COLS: &str = "id, kind, chapter, pos, quote, prefix, suffix, color, note, data, created";

/// WittyComics' database.
pub struct Db {
    conn: Mutex<Connection>,
    now: Box<dyn Fn() -> i64 + Send + Sync>,
}

fn unix_millis() -> i64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_millis() as i64)
}

impl Db {
    /// Opens (and makes, or brings up to date) the database under `data`.
    pub fn open(data: &Path) -> Result<Self, Error> {
        if data.as_os_str().is_empty() {
            return Err(Error::NoFolder);
        }
        let dir = data.join(FOLDER);
        make_folder(&dir).map_err(Error::Io)?;
        Self::at(Connection::open(dir.join(FILE))?, Box::new(unix_millis))
    }

    /// A database in memory with a clock of its own, for tests.
    pub fn at(conn: Connection, now: Box<dyn Fn() -> i64 + Send + Sync>) -> Result<Self, Error> {
        conn.busy_timeout(std::time::Duration::from_millis(5000))?;
        let _ = conn.pragma_update(None, "journal_mode", "WAL");
        let db = Self { conn: Mutex::new(conn), now };
        db.migrate()?;
        Ok(db)
    }

    pub(crate) fn c(&self) -> std::sync::MutexGuard<'_, Connection> {
        self.conn.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    /// Now, in Unix seconds.
    pub(crate) fn seconds(&self) -> i64 {
        (self.now)() / 1000
    }

    fn migrate(&self) -> Result<(), Error> {
        let mut c = self.c();
        c.execute("CREATE TABLE IF NOT EXISTS schema (version INTEGER NOT NULL)", [])?;
        let v: i64 = c.query_row("SELECT COALESCE(MAX(version), 0) FROM schema", [], |r| r.get(0))?;
        for (i, sql) in MIGRATIONS.iter().enumerate().skip(v as usize) {
            let tx = c.transaction()?;
            tx.execute_batch(sql)?;
            tx.execute("DELETE FROM schema", [])?;
            tx.execute("INSERT INTO schema(version) VALUES(?)", [i as i64 + 1])?;
            tx.commit()?;
        }
        Ok(())
    }

    /// Writes what the write-ahead log holds into the file, so a copy of the file is whole.
    pub fn flush(&self) -> Result<(), Error> {
        self.c().query_row("PRAGMA wal_checkpoint(TRUNCATE)", [], |_| Ok(())).optional()?;
        Ok(())
    }

    /// A person's annotations in a comic, in the order of its pages.
    pub fn annotations(&self, user: &str, item: &str) -> Result<Vec<Annotation>, Error> {
        let c = self.c();
        let mut q = c.prepare(&format!("SELECT {COLS} FROM annotations WHERE user_id = ? AND item_id = ? ORDER BY chapter, pos, id"))?;
        Ok(q.query_map(params![user, item], annotation)?.collect::<Result<_, _>>()?)
    }

    /// Adds one, unless the person has [`MAX_ANNOTATIONS`] in this comic already.
    pub fn add_annotation(&self, user: &str, item: &str, a: &NewAnnotation) -> Result<Annotation, Error> {
        let c = self.c();
        let n: i64 =
            c.query_row("SELECT COUNT(*) FROM annotations WHERE user_id = ? AND item_id = ?", params![user, item], |r| r.get(0))?;
        if n >= MAX_ANNOTATIONS {
            return Err(Error::TooMany);
        }
        c.execute(
            "INSERT INTO annotations (user_id, item_id, kind, chapter, pos, quote, prefix, suffix, color, note, data, created)
             VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)",
            params![
                user,
                item,
                a.kind,
                a.chapter,
                a.pos,
                clip(&a.quote, MOST_QUOTE),
                clip(&a.prefix, MOST_AROUND),
                clip(&a.suffix, MOST_AROUND),
                a.color,
                clip(&a.note, MOST_WORDS),
                a.data,
                self.seconds()
            ],
        )?;
        let id = c.last_insert_rowid();
        Ok(c.query_row(&format!("SELECT {COLS} FROM annotations WHERE id = ?"), [id], annotation)?)
    }

    /// Changes what a patch names of one of the person's annotations in this comic.
    pub fn update_annotation(&self, user: &str, item: &str, id: i64, p: &AnnotationPatch) -> Result<(), Error> {
        let n = self.c().execute(
            "UPDATE annotations SET
               chapter = COALESCE(?, chapter), pos = COALESCE(?, pos), quote = COALESCE(?, quote), prefix = COALESCE(?, prefix),
               suffix = COALESCE(?, suffix), color = COALESCE(?, color), note = COALESCE(?, note), data = COALESCE(?, data)
             WHERE id = ? AND user_id = ? AND item_id = ?",
            params![
                p.chapter,
                p.pos,
                p.quote.as_deref().map(|s| clip(s, MOST_QUOTE)),
                p.prefix.as_deref().map(|s| clip(s, MOST_AROUND)),
                p.suffix.as_deref().map(|s| clip(s, MOST_AROUND)),
                p.color,
                p.note.as_deref().map(|s| clip(s, MOST_WORDS)),
                p.data,
                id,
                user,
                item
            ],
        )?;
        if n == 0 { Err(Error::NotFound) } else { Ok(()) }
    }

    /// Removes one of the person's annotations in this comic.
    pub fn delete_annotation(&self, user: &str, item: &str, id: i64) -> Result<(), Error> {
        let n = self.c().execute("DELETE FROM annotations WHERE id = ? AND user_id = ? AND item_id = ?", params![id, user, item])?;
        if n == 0 { Err(Error::NotFound) } else { Ok(()) }
    }

    /// A person's reader settings, as the JSON text they were kept as.
    pub fn settings(&self, user: &str) -> Result<Option<String>, Error> {
        Ok(self.c().query_row("SELECT json FROM reader_settings WHERE user_id = ?", [user], |r| r.get(0)).optional()?)
    }

    /// Keeps a person's reader settings, replacing what was there.
    pub fn put_settings(&self, user: &str, json: &str) -> Result<(), Error> {
        self.c().execute(
            "INSERT INTO reader_settings (user_id, json) VALUES (?, ?) ON CONFLICT(user_id) DO UPDATE SET json = excluded.json",
            params![user, json],
        )?;
        Ok(())
    }

    /// The key of the comic a poster was made from for an item, if this module made one.
    pub fn poster_key(&self, item: &str) -> Result<Option<String>, Error> {
        Ok(self.c().query_row("SELECT key FROM posters WHERE item_id = ?", [item], |r| r.get(0)).optional()?)
    }

    /// Notes that an item's poster was made from this comic.
    pub fn put_poster_key(&self, item: &str, key: &str) -> Result<(), Error> {
        self.c().execute(
            "INSERT INTO posters (item_id, key) VALUES (?, ?) ON CONFLICT(item_id) DO UPDATE SET key = excluded.key",
            params![item, key],
        )?;
        Ok(())
    }

    /// Everything kept about an account: its annotations, places and settings.
    pub fn forget_user(&self, user: &str) -> Result<(), Error> {
        self.c().execute("DELETE FROM annotations WHERE user_id = ?", [user])?;
        self.c().execute("DELETE FROM reader_settings WHERE user_id = ?", [user])?;
        self.c().execute("DELETE FROM places WHERE user_id = ?", [user])?;
        Ok(())
    }

    /// Everything kept about an item that was removed from its library.
    pub fn forget_item(&self, item: &str) -> Result<(), Error> {
        self.c().execute("DELETE FROM annotations WHERE item_id = ?", [item])?;
        self.c().execute("DELETE FROM posters WHERE item_id = ?", [item])?;
        self.c().execute("DELETE FROM places WHERE item_id = ?", [item])?;
        Ok(())
    }

    /// Runs statements that change rows, for tests that need a database that is already full.
    #[doc(hidden)]
    pub fn exec(&self, sql: &str) {
        self.c().execute_batch(sql).unwrap();
    }

    /// How many rows a query counts. For tests of what a delete left.
    #[doc(hidden)]
    pub fn count(&self, sql: &str) -> i64 {
        self.c().query_row(sql, [], |r| r.get(0)).unwrap()
    }
}

impl Db {
    /// Every place a person has.
    pub fn places(&self, user: &str) -> Result<HashMap<String, Place>, Error> {
        let c = self.c();
        let mut q = c.prepare_cached("SELECT item_id, position, total, done, at FROM places WHERE user_id = ?")?;
        let rows =
            q.query_map([user], |r| Ok((r.get(0)?, Place { position: r.get(1)?, total: r.get(2)?, done: r.get(3)?, at: r.get(4)? })))?;
        Ok(rows.collect::<Result<_, _>>()?)
    }

    /// The person's place in one book.
    pub fn place(&self, user: &str, item: &str) -> Result<Option<Place>, Error> {
        let c = self.c();
        let one = c
            .query_row("SELECT position, total, done, at FROM places WHERE user_id = ? AND item_id = ?", params![user, item], |r| {
                Ok(Place { position: r.get(0)?, total: r.get(1)?, done: r.get(2)?, at: r.get(3)? })
            })
            .optional()?;
        Ok(one)
    }

    /// Keeps the person's place, replacing the one before.
    pub fn put_place(&self, user: &str, item: &str, p: &Place) -> Result<(), Error> {
        self.put_place_at(user, item, p, self.seconds())
    }

    /// Keeps a place with the time it was reached, as one taken in from elsewhere.
    pub(crate) fn put_place_at(&self, user: &str, item: &str, p: &Place, at: i64) -> Result<(), Error> {
        self.c().execute(
            "INSERT INTO places(user_id, item_id, position, total, done, at) VALUES(?, ?, ?, ?, ?, ?)
             ON CONFLICT(user_id, item_id) DO UPDATE SET
               position = excluded.position, total = excluded.total, done = excluded.done, at = excluded.at",
            params![user, item, p.position, p.total, p.done, at],
        )?;
        Ok(())
    }
}

/// Makes the folder, for its owner alone.
fn make_folder(dir: &Path) -> std::io::Result<()> {
    let mut b = std::fs::DirBuilder::new();
    b.recursive(true);
    #[cfg(unix)]
    std::os::unix::fs::DirBuilderExt::mode(&mut b, 0o700);
    b.create(dir)
}
