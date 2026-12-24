// SPDX-License-Identifier: AGPL-3.0-or-later
//
// WittyComics - Comics and manga: pages, spreads, vertical strips, either reading direction.
// Copyright (C) 2026 WittyWilla and contributors
//
// This program is free software: you can redistribute it and/or modify
// it under the terms of the GNU Affero General Public License as published
// by the Free Software Foundation, either version 3 of the License, or
// (at your option) any later version.
//
// This program is distributed in the hope that it will be useful,
// but WITHOUT ANY WARRANTY; without even the implied warranty of
// MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE. See the
// GNU Affero General Public License for more details.
//
// You should have received a copy of the GNU Affero General Public License
// along with this program. If not, see <https://www.gnu.org/licenses/>.

//! WittyComics, a module for WittyMediaServer (module API 7): it takes comics apart for the reader
//! view (the page count and each page as a picture, for CBZ, CBR, CB7, CBT and DjVu), tells the
//! server's scan what a comic says about itself and gives it a poster, and keeps what each person
//! keeps while reading (annotations, places, reader settings), and draws the pages of a bookshelf.
//!
//! The same program is the child that reads hostile archives (RAR, 7-Zip, TAR): it is started with
//! the comic crate's worker argument, and then does nothing else.

use serde::Deserialize;
use serde_json::Value;
use std::process::ExitCode;
use std::sync::{
    Arc, OnceLock,
    atomic::{AtomicUsize, Ordering},
};
use std::time::Duration;
use witty::{
    Cx, Module, Problem, events,
    host::ListItemsParams,
    module::{BackupPrepared, Describe, Described, Event, Identified, Identify, Uninstall},
};
use wittycomics::{
    CACHE,
    comics::{Comics, is_comic_name},
    files,
    model::{self, Fail},
    noted::Noted,
    ranges::{ClientHost, Hosting},
    routes::{self, App},
    scan::{self, ClientPictures, Poster},
    sources::{self, Shelves},
    state,
    store::Db,
};

/// What an event of an item says.
#[derive(Deserialize)]
struct ItemChange {
    item: String,
    /// The kind of item: comics are books.
    #[serde(default)]
    kind: Option<String>,
}

/// One poster at a time: a scan that adds a shelf of comics sends an event for each, and each is
/// a look into a comic.
static POSTERS: tokio::sync::Semaphore = tokio::sync::Semaphore::const_new(1);

/// What has been said of comics with no poster.
static NOTED: OnceLock<Noted> = OnceLock::new();

/// An account was deleted, or an item removed: what the module kept of it goes too.
async fn forget(app: Arc<App>, event: Event) -> Result<(), Problem> {
    app.shelves.clear();
    Ok(app.state.heard(&event.r#type, &event.data)?)
}

/// Whether a change of an item of this kind may be a comic's. Everything that is added to any library is heard: a
/// song is none of this module's, and costs no call. A server may call an item in a books library a video until it
/// is described; the item itself is still checked after this.
fn heard(kind: Option<&str>) -> bool {
    kind.is_none_or(|k| k == scan::BOOK_KIND || k == scan::COMIC_KIND || k == "video")
}

/// A comic was added or changed: it gets a poster from its pages, if it has none of this file's.
async fn poster(app: Arc<App>, cx: Cx, event: Event) -> Result<(), Problem> {
    let Ok(change) = serde_json::from_value::<ItemChange>(event.data) else { return Ok(()) };
    if !heard(change.kind.as_deref()) {
        return Ok(());
    }
    app.shelves.clear();
    let _turn = POSTERS.acquire().await.map_err(model::Fail::failed)?;
    let host: Arc<dyn Hosting> = ClientHost::module(&cx);
    let pictures = ClientPictures(cx.host_as_module().clone());
    let db = app.state.db()?;
    offer(&app, &host, &pictures, &db, &change.item).await;
    Ok(())
}

/// Gives a comic its poster, and says once why one has none. A comic that can't be read is left: the scan's other work
/// is not its to stop.
async fn offer(app: &App, host: &Arc<dyn Hosting>, pictures: &ClientPictures, db: &Db, item: &str) -> Option<Poster> {
    let files = host.files(item).await.ok()?;
    let file = files.first().filter(|f| is_comic_name(&f.name) || is_comic_name(&f.path))?;
    let noted = NOTED.get_or_init(|| Noted::new(witty::data()));
    if noted.hopeless(item, file.size) {
        return None;
    }
    let say = |reason: &str, hopeless: bool| noted.warn(item, &file.name, file.size, reason, hopeless);
    match scan::poster(&app.comics, host, pictures, db, item).await {
        Ok(done) => {
            match done {
                Poster::NoPicture => say("no page of it could be made into a poster", true),
                Poster::Refused => say("the server refused the picture", false),
                _ => false,
            };
            Some(done)
        }
        // Only a file that is wrong in itself stays wrong.
        Err(f) => {
            say(&f.message, f.status == 422);
            None
        }
    }
}

/// One walk at a time, and how many are asked for: the server leaves the module running while there are any.
static WALK: tokio::sync::Semaphore = tokio::sync::Semaphore::const_new(1);
static WALKING: AtomicUsize = AtomicUsize::new(0);

/// How many titles a walk asks the server for at once, and how long it rests after one and after that many, so that
/// a small computer hardly notices it.
const BATCH: i64 = 20;
const REST: Duration = Duration::from_millis(200);
const BETWEEN: Duration = Duration::from_secs(2);

/// Offers a cover to each title with no picture of its own: of one library, or of every books library. The work goes
/// on after the call that asked for it is answered.
fn walk(app: Arc<App>, cx: &Cx, library: Option<String>) {
    let client = cx.host_as_module().clone();
    let host: Arc<dyn Hosting> = ClientHost::module(cx);
    WALKING.fetch_add(1, Ordering::SeqCst);
    tokio::spawn(async move {
        if let Ok(_one) = WALK.acquire().await {
            let pictures = ClientPictures(client.clone());
            let kind = library.is_none().then(|| "books".to_owned());
            let mut ask = ListItemsParams { library, library_kind: kind, limit: Some(BATCH), ..Default::default() };
            'walk: loop {
                let Ok(page) = client.list_items(&ask).await else { break };
                for item in page.items {
                    if item.pictures.as_ref().is_some_and(|p| p.poster.is_some()) {
                        continue;
                    }
                    if !heard(Some(&item.kind)) {
                        continue;
                    }
                    let Ok(_turn) = POSTERS.acquire().await else { break 'walk };
                    let Ok(db) = app.state.db() else { break 'walk };
                    // It has no picture, whatever was once made of its file.
                    if db.put_poster_key(&item.id, "").is_err() {
                        break 'walk;
                    }
                    match offer(&app, &host, &pictures, &db, &item.id).await {
                        // A server that refuses one refuses them all.
                        Some(Poster::Refused) => break 'walk,
                        Some(Poster::Set) => app.shelves.clear(),
                        _ => {}
                    }
                    tokio::time::sleep(REST).await;
                }
                match page.next {
                    Some(next) if ask.cursor.as_ref() != Some(&next) => ask.cursor = Some(next),
                    _ => break,
                }
                tokio::time::sleep(BETWEEN).await;
            }
        }
        WALKING.fetch_sub(1, Ordering::SeqCst);
    });
}

/// A scan finished: what it left without a cover is offered one, so that none waits for its file to change.
async fn scanned(app: Arc<App>, cx: Cx, event: Event) -> Result<(), Problem> {
    if let Some(library) = event.data.get("library").and_then(Value::as_str) {
        walk(app, &cx, Some(library.to_owned()));
    }
    Ok(())
}

/// This version took over from another: the titles already there get their covers with nobody doing anything.
async fn upgraded(app: Arc<App>, cx: Cx) -> Result<(), Problem> {
    NOTED.get_or_init(|| Noted::new(witty::data())).look_again();
    walk(app, &cx, None);
    Ok(())
}

/// The module is being removed.
async fn uninstall(app: Arc<App>, u: Uninstall) -> Result<(), Problem> {
    app.state.uninstall(u.remove_data).map_err(|e| Problem::new(500, "COMICS500", "WittyComics couldn't remove its data", e.to_string()))
}

/// The person behind a call of the shared feature: nobody is refused, and a profile that may not read has no notes.
fn asker(cx: &Cx) -> Result<sources::Viewer, Fail> {
    model::who_of(cx.person())?;
    sources::viewer(cx).ok_or_else(Fail::not_found)
}

fn asked<T: serde::de::DeserializeOwned>(request: Value) -> Result<T, Fail> {
    serde_json::from_value(request).map_err(|_| Fail::bad("that isn't what the call takes"))
}

fn said(answer: &impl serde::Serialize) -> Result<Value, Problem> {
    serde_json::to_value(answer).map_err(|e| Fail::failed(e).into())
}

/// The shared feature `notes.comic`: the person's notes, for WittyInk's page of every reader's notes.
fn share(module: Module, app: &Arc<App>) -> Module {
    const NAME: &str = "notes.comic";
    let [a, b, c] = std::array::from_fn::<Arc<App>, 3, _>(|_| app.clone());
    module
        .feature(NAME, "list", move |cx: Cx, r: Value| {
            let app = a.clone();
            async move {
                let who = asker(&cx)?;
                let db = app.state.db()?;
                said(&files::shared_list(&db, &app.shelves, cx.host(), &routes::copies(&app, &cx), &who, &asked(r)?).await?)
            }
        })
        .feature(NAME, "remove", move |cx: Cx, r: Value| {
            let app = b.clone();
            async move {
                let who = asker(&cx)?;
                let db = app.state.db()?;
                files::shared_remove(&db, cx.host(), &who, &asked(r)?).await?;
                Ok::<Value, Problem>(serde_json::json!({}))
            }
        })
        .feature(NAME, "add", move |cx: Cx, r: Value| {
            let app = c.clone();
            async move {
                let who = asker(&cx)?;
                let db = app.state.db()?;
                let ask = asked(r)?;
                said(&files::shared_add(&db, &app.shelves, cx.host(), &routes::copies(&app, &cx), &who, ask).await?)
            }
        })
}

// One thread is enough for work that is mostly waiting, and it keeps the module small; the comic
// crate's own work runs on blocking threads.
#[tokio::main(flavor = "current_thread")]
async fn async_main() -> ExitCode {
    let state = state::State::new(witty::data());
    // A host that gives no cache folder: one in the data folder, which backups of the settings leave out.
    let cache = witty::cache().or_else(|| state.dir().map(|d| d.join(CACHE)));
    let exe = std::env::current_exe().unwrap_or_else(|_| "wittycomics".into());
    let app = Arc::new(App {
        state,
        comics: Comics::new(cache, witty_comic::Runner::Child { exe }),
        shelves: Shelves::default(),
        prints: Default::default(),
    });
    let [a, c, d, e, f, g, h, i] = std::array::from_fn::<Arc<App>, 8, _>(|_| app.clone());
    share(sources::register(Module::new(), &app), &app)
        .routes(routes::router(app.clone()))
        .identify(|_, r: Identify| async move { Ok::<Identified, Problem>(scan::identify(&r)) })
        .describe(move |cx, r: Describe| {
            let app = a.clone();
            async move { Ok::<Described, Problem>(scan::describe(&app.comics, &ClientHost::module(&cx), &r).await?) }
        })
        .event(events::USER_DELETED, move |_, ev| forget(c.clone(), ev))
        .event(events::LIBRARY_ITEM_REMOVED, move |_, ev| forget(d.clone(), ev))
        .event(events::LIBRARY_ITEM_ADDED, {
            let app = app.clone();
            move |cx, ev| poster(app.clone(), cx, ev)
        })
        .busy(|| WALKING.load(Ordering::SeqCst) > 0)
        .upgrade({
            let app = app.clone();
            move |cx, _| upgraded(app.clone(), cx)
        })
        .event(events::LIBRARY_SCAN_FINISHED, move |cx, ev| scanned(i.clone(), cx, ev))
        .event(events::LIBRARY_ITEM_CHANGED, move |cx, ev| poster(e.clone(), cx, ev))
        .backup(move |_| {
            let app = f.clone();
            async move { Ok(app.state.flush().map(|()| BackupPrepared::default())?) }
        })
        .quiesce(move |_| {
            let app = g.clone();
            async move { Ok(app.state.quiesce()?) }
        })
        .restore({
            let app = app.clone();
            move |_| {
                let app = app.clone();
                async move {
                    app.state.restore();
                    Ok(())
                }
            }
        })
        .uninstall(move |_, u| uninstall(h.clone(), u))
        .run()
        .await
}

fn main() -> ExitCode {
    // A child that reads a hostile archive is this same program: nothing else of it starts.
    let args: Vec<String> = std::env::args().collect();
    if witty_comic::worker::is_worker(&args) {
        return witty_comic::worker::run(&args);
    }
    async_main()
}

#[cfg(test)]
mod tests {
    use super::heard;

    #[test]
    fn an_item_called_a_video_is_looked_at() {
        for kind in [None, Some("book"), Some("comic"), Some("video")] {
            assert!(heard(kind), "{kind:?}");
        }
        assert!(!heard(Some("track")));
    }
}
