// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
#![allow(missing_docs)]

//! The module's routes without a server: what each one answers, from the same functions the router calls,
//! and that the router and api.json name the same operations.

mod common;

use common::*;
use serde_json::{Value, json};
use witty::web::IntoResponse;
use witty_comic::Runner;
use wittycomics::comics::Comics;
use wittycomics::model::{Fail, Who};
use wittycomics::routes::{self, ROUTES};
use wittycomics::state::State;
use wittycomics::store::Db;

fn state() -> State {
    State::with(Db::at(rusqlite::Connection::open_in_memory().unwrap(), Box::new(|| 1_700_000_000_000)).unwrap())
}

fn who(id: i64) -> Who {
    Who { id: id.to_string(), name: format!("person {id}") }
}

fn ok((status, v): (u16, Value)) -> (u16, Value) {
    (status, v)
}

fn comics(dir: &std::path::Path) -> Comics {
    Comics::new(Some(dir.join("cache")), Runner::InProcess)
}

#[test]
fn the_router_and_api_json_name_the_same_operations() {
    let api: Value =
        serde_json::from_str(&std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/../../api.json")).unwrap()).unwrap();
    let mut documented = Vec::new();
    for (path, item) in api["paths"].as_object().unwrap() {
        for (method, op) in item.as_object().unwrap() {
            documented.push((
                method.to_uppercase(),
                path.clone(),
                op["operationId"].as_str().unwrap().to_string(),
                op["x-witty-auth"].as_str().unwrap().to_string(),
            ));
        }
    }
    let mut routed: Vec<(String, String, String)> = ROUTES.iter().map(|(m, p, o)| (m.to_string(), p.to_string(), o.to_string())).collect();
    routed.sort();
    let mut docs: Vec<(String, String, String)> = documented.iter().map(|d| (d.0.clone(), d.1.clone(), d.2.clone())).collect();
    docs.sort();
    assert_eq!(routed, docs);
    // The host's four are the host's, and the rest are the person's.
    for (_, _, op, auth) in &documented {
        let host = ["readerInfo", "readerPage", "readerChapter", "readerSearch"].contains(&op.as_str());
        assert_eq!(auth, if host { "host" } else { "user" }, "{op}");
    }
}

#[tokio::test]
async fn info_and_pages_answer_what_the_host_asks_with_the_right_content_type() {
    let (z, pages) = {
        let p: Vec<Vec<u8>> = vec![png(1, 300), jpeg(2, 300)];
        (zip(&[("1.png", &p[0]), ("2.jpg", &p[1])]), p)
    };
    let (s, d) = (Server::new(), tempfile::tempdir().unwrap());
    s.put("12", vec![("a.cbz".into(), z)]);
    let (h, c) = (host(&s), comics(d.path()));
    assert_eq!(ok(routes::do_info(&c, &h, "12").await.unwrap()), (200, json!({"pages": 2})));
    let p = routes::do_page(&c, &h, "12", "1").await.unwrap();
    assert_eq!((p.content_type, p.bytes), ("image/jpeg", pages[1].clone()));
    let p = routes::do_page(&c, &h, "12", "0").await.unwrap();
    assert_eq!(p.content_type, "image/png");
    // Not a page number, past the end, not an item id, not found.
    for (item, n, status) in [
        ("12", "x", 404),
        ("12", "-1", 404),
        ("12", "2", 404),
        ("12", "99999999999999999999", 404),
        ("../x", "0", 404),
        ("", "0", 404),
        ("nothing", "0", 404),
    ] {
        let e = routes::do_page(&c, &h, item, n).await.err().unwrap();
        assert_eq!(e.status, status, "{item} {n}");
    }
    let e = routes::do_info(&c, &h, "a b").await.unwrap_err();
    assert_eq!(e.status, 404);
}

#[tokio::test]
async fn a_comic_the_person_may_not_see_is_not_found_and_leaks_nothing() {
    let (s, d) = (Server::new(), tempfile::tempdir().unwrap());
    s.put("12", vec![("a.cbz".into(), zip(&[("1.png", &png(1, 100))]))]);
    s.hide("12");
    let (h, c) = (host(&s), comics(d.path()));
    let e = routes::do_info(&c, &h, "12").await.unwrap_err();
    assert_eq!((e.status, e.message.as_str()), (404, "not found"));
    assert_eq!(routes::do_page(&c, &h, "12", "0").await.err().unwrap().status, 404);
    // And the person's own routes check it too: no annotation is kept for a comic nobody may see.
    let st = state();
    let body = br#"{"kind":"bookmark","chapter":1}"#;
    assert_eq!(routes::do_add_annotation(&st, &h, &who(1), "12", body).await.unwrap_err().status, 404);
    assert_eq!(routes::do_annotations(&st, &h, &who(1), "12").await.unwrap().1, json!({"annotations": []}));
}

#[test]
fn chapters_and_searches_are_not_for_comics() {
    for what in ["A chapter", "A search"] {
        let r = Fail::not_for_comics(what).into_response();
        assert_eq!(r.status().as_u16(), 409);
        assert_eq!(r.headers()["content-type"], "application/problem+json");
    }
}

#[tokio::test]
async fn a_problem_is_problem_json_with_the_code_and_the_words() {
    let r = Fail::new(422, "damaged", "a damaged comic").into_response();
    assert_eq!(r.status().as_u16(), 422);
    assert_eq!(r.headers()["content-type"], "application/problem+json");
    let body = axum_body(r).await;
    assert_eq!(body["code"], "damaged");
    assert_eq!(body["status"], 422);
    assert_eq!(body["detail"], "a damaged comic");
    assert_eq!(body["error"], body["detail"]);
    let r = Fail::not_for_comics("A chapter").into_response();
    let body = axum_body(r).await;
    assert_eq!((body["code"].as_str(), body["title"].as_str()), (Some("WM4016"), Some("Not for this kind of book")));
}

async fn axum_body(r: witty::web::Response) -> Value {
    use http_body_util::BodyExt;
    let b = r.into_body().collect().await.unwrap().to_bytes();
    serde_json::from_slice(&b).unwrap()
}

#[tokio::test]
async fn annotations_are_kept_per_person_and_per_comic() {
    let (s, d) = (Server::new(), tempfile::tempdir().unwrap());
    s.put("12", vec![("a.cbz".into(), zip(&[("1.png", &png(1, 100))]))]);
    s.put("13", vec![("b.cbz".into(), zip(&[("1.png", &png(1, 100))]))]);
    let (h, _c) = (host(&s), comics(d.path()));
    let st = state();
    let add = |who: &Who, item: &str, body: &str| {
        let (h, st, who, item, body) = (h.clone(), &st, who.clone(), item.to_string(), body.to_string());
        async move { routes::do_add_annotation(st, &h, &who, &item, body.as_bytes()).await }
    };
    let (status, made) =
        add(&who(1), "12", r#"{"kind":"highlight","chapter":4,"pos":0.5,"quote":"q","color":"yellow","note":"n"}"#).await.unwrap();
    assert_eq!(status, 201);
    let id = made["annotation"]["id"].as_i64().unwrap();
    assert_eq!((made["annotation"]["created"].as_i64(), made["annotation"]["kind"].as_str()), (Some(1_700_000_000), Some("highlight")));
    add(&who(1), "12", r#"{"kind":"bookmark","chapter":2}"#).await.unwrap();
    add(&who(2), "12", r#"{"kind":"bookmark","chapter":9}"#).await.unwrap();
    add(&who(1), "13", r#"{"kind":"ink","chapter":0,"data":"{}"}"#).await.unwrap();
    // Each person sees their own, in the order of the pages.
    let list = async |w: i64, item: &str| {
        routes::do_annotations(&st, &h, &who(w), item).await.unwrap().1["annotations"]
            .as_array()
            .unwrap()
            .iter()
            .map(|a| a["chapter"].as_i64().unwrap())
            .collect::<Vec<_>>()
    };
    assert_eq!(list(1, "12").await, [2, 4]);
    assert_eq!(list(2, "12").await, [9]);
    assert_eq!(list(1, "13").await, [0]);
    // Another person's, or another comic's, id is not found, and changes nothing.
    assert_eq!(routes::do_update_annotation(&st, &h, &who(2), "12", &id.to_string(), br#"{"note":"x"}"#).await.unwrap_err().status, 404);
    assert_eq!(routes::do_update_annotation(&st, &h, &who(1), "13", &id.to_string(), br#"{"note":"x"}"#).await.unwrap_err().status, 404);
    assert_eq!(routes::do_remove_annotation(&st, &h, &who(2), "12", &id.to_string()).await.unwrap_err().status, 404);
    assert_eq!(routes::do_remove_annotation(&st, &h, &who(1), "12", "x").await.unwrap_err().status, 404);
    // The person's own change what the patch names, and nothing else.
    routes::do_update_annotation(&st, &h, &who(1), "12", &id.to_string(), br#"{"note":"changed","pos":0.75}"#).await.unwrap();
    let a = routes::do_annotations(&st, &h, &who(1), "12").await.unwrap().1["annotations"][1].clone();
    assert_eq!(
        (a["note"].as_str(), a["pos"].as_f64(), a["quote"].as_str(), a["color"].as_str(), a["chapter"].as_i64()),
        (Some("changed"), Some(0.75), Some("q"), Some("yellow"), Some(4))
    );
    routes::do_remove_annotation(&st, &h, &who(1), "12", &id.to_string()).await.unwrap();
    assert_eq!(list(1, "12").await, [2]);
    assert_eq!(routes::do_remove_annotation(&st, &h, &who(1), "12", &id.to_string()).await.unwrap_err().status, 404);
}

#[tokio::test]
async fn annotations_that_are_not_what_the_route_takes_are_refused() {
    let (s, d) = (Server::new(), tempfile::tempdir().unwrap());
    s.put("12", vec![("a.cbz".into(), zip(&[("1.png", &png(1, 100))]))]);
    let (h, _c) = (host(&s), comics(d.path()));
    let st = state();
    let w = who(1);
    for body in [
        "not json".to_string(),
        r#"{"kind":"scribble"}"#.to_string(),
        r#"{"kind":"bookmark","chapter":-1}"#.to_string(),
        r#"{"kind":"bookmark","extra":1}"#.to_string(),
        r#"{"kind":"bookmark","note":"#.to_string() + &format!("\"{}\"}}", "n".repeat(8001)),
        r#"{"nothing":1}"#.to_string(),
        r#"{"annotation":{"kind":"bookmark"}}"#.to_string(),
    ] {
        let e = routes::do_add_annotation(&st, &h, &w, "12", body.as_bytes()).await.unwrap_err();
        assert_eq!(e.status, 400, "{}", &body[..body.len().min(60)]);
    }
    // Ink is at most 256 KB; a body is at most that and a little more.
    let ink = format!(r#"{{"kind":"ink","data":"{}"}}"#, "x".repeat((256 << 10) + 1));
    assert_eq!(routes::do_add_annotation(&st, &h, &w, "12", ink.as_bytes()).await.unwrap_err().status, 413);
    let huge = vec![b' '; routes::MAX_ANNOTATION_BODY + 1];
    assert_eq!(routes::do_add_annotation(&st, &h, &w, "12", &huge).await.unwrap_err().status, 413);
    assert_eq!(routes::do_update_annotation(&st, &h, &w, "12", "1", &huge).await.unwrap_err().status, 413);
    let ink_ok = format!(r#"{{"kind":"ink","data":"{}"}}"#, "x".repeat(256 << 10));
    assert_eq!(routes::do_add_annotation(&st, &h, &w, "12", ink_ok.as_bytes()).await.unwrap().0, 201);
}

#[tokio::test]
async fn a_person_may_keep_20000_annotations_in_a_comic_and_no_more() {
    let (s, _d) = (Server::new(), tempfile::tempdir().unwrap());
    s.put("12", vec![("a.cbz".into(), zip(&[("1.png", &png(1, 100))]))]);
    let db = Db::at(rusqlite::Connection::open_in_memory().unwrap(), Box::new(|| 5)).unwrap();
    let new = wittycomics::store::NewAnnotation { kind: "bookmark".into(), ..Default::default() };
    // Nineteen thousand nine hundred and ninety nine are there; the 20000th is the last the person may add.
    db.exec("WITH RECURSIVE n(i) AS (SELECT 1 UNION ALL SELECT i + 1 FROM n WHERE i < 19999) INSERT INTO annotations (user_id, item_id, kind, created) SELECT 1, '12', 'bookmark', 0 FROM n");
    db.add_annotation("1", "12", &new).unwrap();
    assert_eq!(db.annotations("1", "12").unwrap().len() as i64, wittycomics::store::MAX_ANNOTATIONS);
    let e: Fail = db.add_annotation("1", "12", &new).unwrap_err().into();
    assert_eq!((e.status, e.code), (409, "COMICS409"));
    // Another person, another comic: not affected.
    db.add_annotation("2", "12", &new).unwrap();
    db.add_annotation("1", "13", &new).unwrap();
}

#[test]
fn reader_settings_are_a_persons_own_at_most_16_kb_and_the_study_tools_go_to_wittyink() {
    let st = state();
    let get = |w: i64, ink: Option<witty_ink::Values>| routes::do_get_settings(&st, &who(w), ink).unwrap();
    assert_eq!(get(1, None), (200, json!({"values": {}})));
    let put = |w: i64, b: &str| routes::do_put_settings(&st, &who(w), b.as_bytes());
    let kept = put(1, r#"{"values":{"books":{"k":{"mode":"strip"}},"pressure":false,"meaningBlue":"Plot"}}"#).unwrap();
    // The study tools' choices are not kept here: they are WittyInk's.
    assert_eq!(kept.ink.keys().map(String::as_str).collect::<Vec<_>>(), ["meaningBlue", "pressure"]);
    assert_eq!(get(1, None).1["values"], json!({"books": {"k": {"mode": "strip"}}}));
    // WittyInk's choices are merged into what the person gets; without WittyInk there are none.
    let ink: witty_ink::Values = [("pressure".to_string(), json!(false))].into_iter().collect();
    assert_eq!(get(1, Some(ink)).1["values"]["pressure"], false);
    assert!(get(1, Some(witty_ink::Values::new())).1["values"].get("pressure").is_none());
    assert_eq!(get(2, None).1, json!({"values": {}}));
    // Replaces, not merges.
    put(1, r#"{"values":{"a":1}}"#).unwrap();
    assert_eq!(get(1, None).1, json!({"values": {"a": 1}}));
    let big = format!(r#"{{"values":{{"pad":"{}"}}}}"#, "x".repeat(16 << 10));
    assert_eq!(put(1, &big).err().unwrap().status, 413);
    assert_eq!(routes::do_put_settings(&st, &who(1), &vec![b' '; routes::MAX_SETTINGS_BODY + 1]).err().unwrap().status, 413);
    for bad in ["{}", r#"{"values":[1]}"#, r#"{"values":"x"}"#, "nonsense"] {
        assert_eq!(put(1, bad).err().unwrap().status, 400, "{bad}");
    }
    let fits = format!(r#"{{"values":{{"pad":"{}"}}}}"#, "x".repeat((16 << 10) - 20));
    put(1, &fits).unwrap();
}

#[test]
fn what_an_account_kept_goes_with_it_and_so_does_what_a_removed_item_had() {
    let st = state();
    let db = st.db().unwrap();
    let new = wittycomics::store::NewAnnotation { kind: "bookmark".into(), ..Default::default() };
    for (u, i) in [("1", "a"), ("1", "b"), ("2", "a")] {
        db.add_annotation(u, i, &new).unwrap();
    }
    db.put_settings("1", "{}").unwrap();
    db.put_settings("2", "{}").unwrap();
    db.put_poster_key("a", "k").unwrap();
    st.heard("user.deleted", &json!({"user": "1"})).unwrap();
    assert_eq!((db.count("SELECT COUNT(*) FROM annotations"), db.count("SELECT COUNT(*) FROM reader_settings")), (1, 1));
    st.heard("library.item.removed", &json!({"item": "a"})).unwrap();
    assert_eq!((db.count("SELECT COUNT(*) FROM annotations"), db.count("SELECT COUNT(*) FROM posters")), (0, 0));
    // Events that name nothing, or something else, do nothing.
    for (k, d) in [
        ("user.deleted", json!({})),
        ("user.deleted", json!({"user": ""})),
        ("library.item.removed", json!({"item": ""})),
        ("library.item.added", json!({"item": "x"})),
    ] {
        st.heard(k, &d).unwrap();
    }
    assert_eq!(db.count("SELECT COUNT(*) FROM reader_settings"), 1);
}

#[test]
fn the_database_lives_in_the_data_folder_and_survives_a_backup_and_a_restore() {
    let dir = tempfile::tempdir().unwrap();
    let st = State::new(Some(dir.path().to_path_buf()));
    st.db().unwrap().put_settings("1", r#"{"a":1}"#).unwrap();
    assert!(dir.path().join("db/comics.db").is_file(), "under db/, which a backup takes");
    st.flush().unwrap();
    // The copy of the file alone has what was kept: the log was written into it.
    let copy = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(copy.path().join("db")).unwrap();
    std::fs::copy(dir.path().join("db/comics.db"), copy.path().join("db/comics.db")).unwrap();
    let other = State::new(Some(copy.path().to_path_buf()));
    assert_eq!(other.db().unwrap().settings("1").unwrap().as_deref(), Some(r#"{"a":1}"#));
    // Quiet: no more writes; restore opens what is there now.
    st.quiesce().unwrap();
    assert_eq!(st.db().err().unwrap().status, 503);
    st.restore();
    assert_eq!(st.db().unwrap().settings("1").unwrap().as_deref(), Some(r#"{"a":1}"#));
    // Uninstall keeps the folder, or removes all of it.
    st.uninstall(false).unwrap();
    assert!(dir.path().join("db").is_dir());
    st.uninstall(true).unwrap();
    assert!(!dir.path().exists());
    st.uninstall(true).unwrap();
    // No data folder: said in words, never a crash.
    assert_eq!(State::new(None).db().err().unwrap().status, 503);
}

#[tokio::test]
async fn notes_follow_what_the_person_may_open() {
    let st = state();
    let server = Server::new();
    server.hide("12");
    let h = host(&server);
    let w = who(1);
    assert_eq!(routes::do_annotations(&st, &h, &w, "12").await.unwrap_err().status, 404);
    assert_eq!(routes::do_update_annotation(&st, &h, &w, "12", "1", br#"{"note":"x"}"#).await.unwrap_err().status, 404);
    assert_eq!(routes::do_remove_annotation(&st, &h, &w, "12", "1").await.unwrap_err().status, 404);
}
