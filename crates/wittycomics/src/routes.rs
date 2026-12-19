// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! The module's routes (`api.json`). The four the host reads a book with (`readerInfo`,
//! `readerPage`, `readerChapter`, `readerSearch`) are for the host alone; the rest are for the person
//! reading: their annotations in a comic, and their reader settings.
//! The server passes them on at /api/v2/modules/wittycomics/..., once it has checked who asks.

use crate::comics::Comics;
use crate::model::{Fail, Who, who};
use crate::ranges::{ClientHost, Hosting};
use crate::state::State;
use crate::store::{AnnotationPatch, MAX_SETTINGS, NewAnnotation};
use bytes::Bytes;
use serde::Serialize;
use serde_json::{Value, json};
use std::sync::Arc;
use witty::{
    Cx,
    web::{IntoResponse, Path, Response, Router, StatusCode, get, header, put},
};

/// Every route, as `api.json` names them: the method, the path and the operation.
pub const ROUTES: &[(&str, &str, &str)] = &[
    ("GET", "/reader/{item}/info", "readerInfo"),
    ("GET", "/reader/{item}/pages/{n}", "readerPage"),
    ("GET", "/reader/{item}/chapter", "readerChapter"),
    ("GET", "/reader/{item}/search", "readerSearch"),
    ("GET", "/reader/{item}/annotations", "listAnnotations"),
    ("POST", "/reader/{item}/annotations", "addAnnotation"),
    ("PUT", "/reader/{item}/annotations/{id}", "updateAnnotation"),
    ("DELETE", "/reader/{item}/annotations/{id}", "deleteAnnotation"),
    ("GET", "/reader/settings", "getReaderSettings"),
    ("PUT", "/reader/settings", "putReaderSettings"),
];

/// The most an annotation's body is: its ink and the rest of it.
pub const MAX_ANNOTATION_BODY: usize = (256 << 10) + (64 << 10);
/// The most the settings' body is: the settings and what wraps them.
pub const MAX_SETTINGS_BODY: usize = MAX_SETTINGS + 256;

/// What the routes share.
pub struct App {
    /// The data folder and its database.
    pub state: State,
    /// Reading comics.
    pub comics: Comics,
}

/// An answer in JSON that nobody keeps.
fn reply<T: Serialize>(status: u16, v: &T) -> Response {
    let body = serde_json::to_vec(v).unwrap_or_default();
    let status = StatusCode::from_u16(status).unwrap_or(StatusCode::OK);
    (status, [(header::CONTENT_TYPE, "application/json"), (header::CACHE_CONTROL, "no-store")], body).into_response()
}

/// What a route answers: the status and the JSON.
pub type Done = Result<(u16, Value), Fail>;

fn limit(body: &[u8], most: usize) -> Result<(), Fail> {
    if body.len() > most { Err(Fail::new(413, "COMICS413", "the request is too large")) } else { Ok(()) }
}

/// A route's item id: what the server calls an item, never empty.
fn item_id(id: &str) -> Result<&str, Fail> {
    if id.is_empty() || id.len() > 64 || !id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_') {
        return Err(Fail::not_found());
    }
    Ok(id)
}

/// GET /reader/{item}/info: `{pages}`.
pub async fn do_info(comics: &Comics, host: &Arc<dyn Hosting>, item: &str) -> Done {
    Ok((200, json!({"pages": comics.info(host, item_id(item)?).await?})))
}

/// A page, and the content type to send it with.
pub struct PageAnswer {
    /// The picture, as it is in the comic.
    pub bytes: Vec<u8>,
    /// Its content type, from its bytes.
    pub content_type: &'static str,
}

/// GET /reader/{item}/pages/{n}
pub async fn do_page(comics: &Comics, host: &Arc<dyn Hosting>, item: &str, n: &str) -> Result<PageAnswer, Fail> {
    let n: usize = n.parse().map_err(|_| Fail::not_found())?;
    let p = comics.page(host, item_id(item)?, n).await?;
    Ok(PageAnswer { bytes: p.bytes, content_type: p.content_type })
}

/// GET /reader/{item}/annotations: `{annotations}`.
pub fn do_annotations(state: &State, who: &Who, item: &str) -> Done {
    Ok((200, json!({"annotations": state.db()?.annotations(who.id, item_id(item)?)?})))
}

fn body<T: serde::de::DeserializeOwned>(b: &[u8]) -> Result<T, Fail> {
    serde_json::from_slice(b).map_err(|_| Fail::bad("the request isn't what the route takes"))
}

/// POST /reader/{item}/annotations {annotation}: only for a comic the person may see.
pub async fn do_add_annotation(state: &State, host: &Arc<dyn Hosting>, who: &Who, item: &str, b: &[u8]) -> Done {
    limit(b, MAX_ANNOTATION_BODY)?;
    let item = item_id(item)?;
    #[derive(serde::Deserialize)]
    struct In {
        annotation: NewAnnotation,
    }
    let a = body::<In>(b)?.annotation;
    a.check()?;
    host.files(item).await?; // the server says no to an item the person may not see
    Ok((201, json!({"annotation": state.db()?.add_annotation(who.id, item, &a)?})))
}

/// PUT /reader/{item}/annotations/{id} {patch}
pub fn do_update_annotation(state: &State, who: &Who, item: &str, id: &str, b: &[u8]) -> Done {
    limit(b, MAX_ANNOTATION_BODY)?;
    #[derive(serde::Deserialize)]
    struct In {
        patch: AnnotationPatch,
    }
    let p = body::<In>(b)?.patch;
    p.check()?;
    state.db()?.update_annotation(who.id, item_id(item)?, id.parse().map_err(|_| Fail::not_found())?, &p)?;
    Ok((200, json!({})))
}

/// DELETE /reader/{item}/annotations/{id}
pub fn do_delete_annotation(state: &State, who: &Who, item: &str, id: &str) -> Done {
    state.db()?.delete_annotation(who.id, item_id(item)?, id.parse().map_err(|_| Fail::not_found())?)?;
    Ok((200, json!({})))
}

/// GET /reader/settings: `{values}`, empty for a person who kept none.
pub fn do_get_settings(state: &State, who: &Who) -> Done {
    let values = match state.db()?.settings(who.id)? {
        Some(t) => serde_json::from_str::<Value>(&t).unwrap_or_else(|_| json!({})),
        None => json!({}),
    };
    Ok((200, json!({"values": values})))
}

/// PUT /reader/settings {values}: replaces what was kept. At most 16 KB written out.
pub fn do_put_settings(state: &State, who: &Who, b: &[u8]) -> Done {
    limit(b, MAX_SETTINGS_BODY)?;
    #[derive(serde::Deserialize)]
    struct In {
        values: serde_json::Map<String, Value>,
    }
    let values = body::<In>(b)?.values;
    let text = serde_json::to_string(&values).map_err(Fail::failed)?;
    if text.len() > MAX_SETTINGS {
        return Err(Fail::new(413, "COMICS413", format!("the reader settings are at most {} KB", MAX_SETTINGS >> 10)));
    }
    state.db()?.put_settings(who.id, &text)?;
    Ok((200, json!({})))
}

fn done(d: Done) -> Result<Response, Fail> {
    d.map(|(status, v)| reply(status, &v))
}

type AppState = witty::web::State<Arc<App>>;

async fn reader_info(witty::web::State(app): AppState, cx: Cx, Path(item): Path<String>) -> Result<Response, Fail> {
    done(do_info(&app.comics, &ClientHost::person(&cx), &item).await)
}

async fn reader_page(witty::web::State(app): AppState, cx: Cx, Path((item, n)): Path<(String, String)>) -> Result<Response, Fail> {
    let p = do_page(&app.comics, &ClientHost::person(&cx), &item, &n).await?;
    let h = [
        (header::CONTENT_TYPE, p.content_type.to_owned()),
        (header::CONTENT_LENGTH, p.bytes.len().to_string()),
        // The address the host signs for a page lives ten minutes: so may the picture.
        (header::CACHE_CONTROL, "private, max-age=600".to_owned()),
        (header::X_CONTENT_TYPE_OPTIONS, "nosniff".to_owned()),
    ];
    Ok((StatusCode::OK, h, p.bytes).into_response())
}

async fn reader_chapter(Path(_item): Path<String>) -> Result<Response, Fail> {
    Err(Fail::not_for_comics("A chapter"))
}

async fn reader_search(Path(_item): Path<String>) -> Result<Response, Fail> {
    Err(Fail::not_for_comics("A search"))
}

async fn list_annotations(witty::web::State(app): AppState, cx: Cx, Path(item): Path<String>) -> Result<Response, Fail> {
    done(do_annotations(&app.state, &who(&cx)?, &item))
}

async fn add_annotation(witty::web::State(app): AppState, cx: Cx, Path(item): Path<String>, b: Bytes) -> Result<Response, Fail> {
    done(do_add_annotation(&app.state, &ClientHost::person(&cx), &who(&cx)?, &item, &b).await)
}

async fn update_annotation(
    witty::web::State(app): AppState,
    cx: Cx,
    Path((item, id)): Path<(String, String)>,
    b: Bytes,
) -> Result<Response, Fail> {
    done(do_update_annotation(&app.state, &who(&cx)?, &item, &id, &b))
}

async fn delete_annotation(witty::web::State(app): AppState, cx: Cx, Path((item, id)): Path<(String, String)>) -> Result<Response, Fail> {
    done(do_delete_annotation(&app.state, &who(&cx)?, &item, &id))
}

async fn get_settings(witty::web::State(app): AppState, cx: Cx) -> Result<Response, Fail> {
    done(do_get_settings(&app.state, &who(&cx)?))
}

async fn put_settings(witty::web::State(app): AppState, cx: Cx, b: Bytes) -> Result<Response, Fail> {
    done(do_put_settings(&app.state, &who(&cx)?, &b))
}

/// The routes, over the module's state.
pub fn router(app: Arc<App>) -> Router {
    Router::new()
        .route("/reader/{item}/info", get(reader_info))
        .route("/reader/{item}/pages/{n}", get(reader_page))
        .route("/reader/{item}/chapter", get(reader_chapter))
        .route("/reader/{item}/search", get(reader_search))
        .route("/reader/{item}/annotations", get(list_annotations).post(add_annotation))
        .route("/reader/{item}/annotations/{id}", put(update_annotation).delete(delete_annotation))
        .route("/reader/settings", get(get_settings).put(put_settings))
        .with_state(app)
}
