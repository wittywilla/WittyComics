// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! What the server's scan asks of the module: which files are comics (so the host lets the module
//! set their poster), what a comic says about itself (ComicInfo.xml, and a folder called manga), and
//! the poster itself, taken from the comic's first page or the page ComicInfo.xml calls the cover.

use crate::comics::{Comics, is_comic_name};
use crate::model::Fail;
use crate::named;
use crate::ranges::{Fut, Hosting};
use crate::store::Db;
use serde_json::json;
use std::sync::Arc;
use witty::{
    HostClient,
    module::{Describe, Described, Identified, Identify},
};

/// The kind of item a comic is, as the server's books library has it.
pub const BOOK_KIND: &str = "book";
/// What the server keeps a comic's archive as; a DjVu file is a book to it.
pub const COMIC_KIND: &str = "comic";

/// The last part of a path.
fn last(path: &str) -> &str {
    path.rsplit(['/', '\\']).next().unwrap_or(path)
}

/// Says whether a file is the module's: a comic by its name. The later parts of a split RAR are not
/// comics of their own.
pub fn identify(r: &Identify) -> Identified {
    let name = last(&r.path);
    if !is_comic_name(name) || witty_comic::is_later_volume(name) {
        return Identified::default();
    }
    // No title here: describe gives it, from ComicInfo.xml or else the file's name.
    // The later parts of a split comic belong to the first. The host leaves out the names no file has.
    let folder = &r.path[..r.path.len() - name.len()];
    let files = witty_comic::later_volumes(name).into_iter().map(|n| format!("{folder}{n}")).collect();
    Identified { claim: true, kind: Some(BOOK_KIND.into()), files, ..Identified::default() }
}

/// Whether a folder of the path is called manga, as a hint that it reads right to left.
fn in_manga_folder(path: &str) -> bool {
    let mut parts: Vec<&str> = path.split(['/', '\\']).collect();
    parts.pop(); // the file's own name
    parts.iter().any(|p| p.eq_ignore_ascii_case("manga"))
}

/// What a comic says about itself: its ComicInfo.xml, and where it says nothing of its series, its file's name and
/// where it is kept.
pub async fn describe(comics: &Comics, host: &Arc<dyn Hosting>, r: &Describe) -> Result<Described, Fail> {
    let files = host.files(&r.item).await?;
    let manga = files.first().is_some_and(|f| in_manga_folder(&f.path) || in_manga_folder(&f.name));
    // A comic whose ComicInfo.xml can't be read is still a comic: the scan goes on without it.
    let info = match comics.comic_info(host, &r.item).await {
        Ok(i) => i.unwrap_or_default(),
        Err(f) => {
            tracing::debug!(cat = "scan", code = f.code, "a comic's ComicInfo.xml wasn't read");
            Default::default()
        }
    };
    let mut fields = info.fields();
    let path = files.first().map_or(r.path.as_str(), |f| if f.path.is_empty() { &f.name } else { &f.path });
    let name = named::parse(path);
    // The name's number is one of the name's series: it says nothing beside another.
    if info.series.is_empty() {
        for (field, value) in [("series", &name.series), ("number", &name.number), ("volume", &name.volume)] {
            if !value.is_empty() && !fields.contains_key(field) {
                fields.insert(field.into(), json!(value));
            }
        }
    }
    let title = info.display_title().or(Some(name.title).filter(|t| !t.is_empty()));
    if !fields.contains_key("reading") && manga {
        fields.insert("reading".into(), json!("rtl"));
    }
    // A ZIP's directory says how many pages it has, for the price of the directory.
    if let Ok(o) = comics.open(host, &r.item).await
        && matches!(o.kind, witty_comic::Kind::Zip)
        && let Ok(pages) = comics.info(host, &r.item).await
    {
        fields.insert("pages".into(), json!(pages));
    }
    Ok(Described { title, year: info.year.or(name.year), fields: fields.into_iter().collect() })
}

/// What setting a poster came to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Put {
    /// The host took it.
    Done,
    /// An administrator chose this item's picture: it stays.
    Kept,
    /// The host won't take pictures for this item (not a claimed one).
    Refused,
}

/// Where a poster is put.
pub trait Pictures: Send + Sync {
    /// Sets an item's poster.
    fn put_poster<'a>(&'a self, item: &'a str, content_type: &'a str, bytes: Vec<u8>) -> Fut<'a, Result<Put, Fail>>;
}

/// The server's `putItemPicture`, as the module.
pub struct ClientPictures(pub HostClient);

impl Pictures for ClientPictures {
    fn put_poster<'a>(&'a self, item: &'a str, content_type: &'a str, bytes: Vec<u8>) -> Fut<'a, Result<Put, Fail>> {
        Box::pin(async move {
            match self.0.put_item_picture(item, "poster", content_type, bytes).await {
                Ok(_) => Ok(Put::Done),
                Err(p) if p.status == 409 => Ok(Put::Kept),
                Err(p) if p.status == 403 => Ok(Put::Refused),
                Err(p) => Err(Fail::from_host(&p)),
            }
        })
    }
}

/// How a request for an item's poster ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Poster {
    /// The item isn't one of this module's comics.
    NotAComic,
    /// The poster was already made from this very file.
    Same,
    /// A poster was set.
    Set,
    /// An administrator's picture was left alone.
    Kept,
    /// The host refused the picture for this item.
    Refused,
    /// The comic has no page that can be a poster.
    NoPicture,
}

/// Sets the poster of an item that is a comic, unless it was made from this file already (a poster
/// put changes the item, and that change is heard too) or an administrator chose another.
pub async fn poster(comics: &Comics, host: &Arc<dyn Hosting>, pictures: &dyn Pictures, db: &Db, item: &str) -> Result<Poster, Fail> {
    let files = host.files(item).await?;
    if !files.first().is_some_and(|f| is_comic_name(&f.name) || is_comic_name(&f.path)) {
        return Ok(Poster::NotAComic);
    }
    let o = comics.open(host, item).await?;
    if db.poster_key(item)?.as_deref() == Some(o.key.as_str()) {
        return Ok(Poster::Same);
    }
    let Some((page, key)) = comics.cover(host, item).await? else { return Ok(Poster::NoPicture) };
    let put = pictures.put_poster(item, page.content_type, page.bytes).await?;
    if put != Put::Refused {
        // Kept too: an administrator's picture is not asked about again until the file changes.
        db.put_poster_key(item, &key)?;
    }
    Ok(match put {
        Put::Done => Poster::Set,
        Put::Kept => Poster::Kept,
        Put::Refused => Poster::Refused,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn id(path: &str) -> Identified {
        identify(&Identify { library: "1".into(), kind: "books".into(), path: path.into(), ..Identify::default() })
    }

    #[test]
    fn the_comic_names_are_claimed_and_nothing_else() {
        for p in ["a/Book 1.cbz", "x.CBR", "y/z.cb7", "w.cbt", "d.djvu", "d.DJV"] {
            let i = id(p);
            assert!(i.claim && i.kind.as_deref() == Some("book") && i.title.is_none(), "{p}");
        }
        for p in ["a/Book.epub", "b.pdf", "c.zip", "d.rar", "cbz", "x.cbz.txt", "a/b.part2.rar", "movie.001", "a.zip.001", "a.7z.001"] {
            assert!(!id(p).claim, "{p}");
        }
    }

    #[test]
    fn the_first_part_of_a_split_comic_brings_the_others() {
        let i = id("Comics/Some Book/Book 1.cb7.001");
        assert!(i.claim);
        assert_eq!(i.files.len(), 63);
        assert_eq!(i.files[0], "Comics/Some Book/Book 1.cb7.002");
        assert_eq!(i.files[62], "Comics/Some Book/Book 1.cb7.064");
        assert_eq!(id("Book.CB7.001").files[0], "Book.CB7.002");
        assert!(!id("Comics/Some Book/Book 1.cb7.002").claim, "a later part is no comic of its own");
        assert!(id("a/Book.cb7").files.is_empty());
    }

    #[test]
    fn a_folder_called_manga_is_right_to_left_and_a_file_is_not_a_folder() {
        assert!(in_manga_folder("Books/Manga/Series/vol1.cbz"));
        assert!(in_manga_folder("manga\\a.cbz"));
        assert!(!in_manga_folder("manga.cbz"));
        assert!(!in_manga_folder("Books/Comics/a.cbz"));
        assert!(!in_manga_folder("Books/mangaka/a.cbz"));
    }
}
