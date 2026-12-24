// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Who is asking, and how the module refuses.

use witty::{
    Problem,
    web::{IntoResponse, Response},
};

/// A refusal: the status, and the words for the person. Never a path, a file name or a book's text.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Fail {
    /// The HTTP status.
    pub status: u16,
    /// A code for programs: the comic crate's own word (`damaged`, `needsdjvu`...), or `COMICS...`.
    pub code: &'static str,
    /// What to tell the person.
    pub message: String,
}

impl Fail {
    /// A refusal.
    pub fn new(status: u16, code: &'static str, message: impl Into<String>) -> Self {
        Self { status, code, message: message.into() }
    }

    /// Nothing there, or nothing the person may see.
    pub fn not_found() -> Self {
        Self::new(404, "COMICS404", "not found")
    }

    /// The request can't be done as it is written.
    pub fn bad(message: impl Into<String>) -> Self {
        Self::new(400, "COMICS400", message)
    }

    /// The server or the database failed. What it was is logged, not told.
    pub fn failed(what: impl std::fmt::Display) -> Self {
        tracing::warn!(cat = "library", "something asked of WittyComics failed: {what}");
        Self::new(500, "COMICS500", "WittyComics couldn't do that just now")
    }

    /// The host's own word for a reader asking for what the book doesn't have (a chapter or a
    /// search of a comic): VIEWS.md's WM4016, which the host answers itself for a view's call.
    pub fn not_for_comics(what: &str) -> Self {
        Self::new(409, "WM4016", format!("{what} isn't for a comic"))
    }

    /// What the host said about a call it refused or failed: nothing found, or not for this
    /// person, is nothing found.
    pub fn from_host(p: &Problem) -> Self {
        if p.status == 404 || p.status == 403 { Self::not_found() } else { Self::failed(p) }
    }

    /// What reading a comic said. Damage is the book's (422, with the crate's own word), and what
    /// may pass is the machine's (503).
    pub fn from_comic(e: witty_comic::Error) -> Self {
        use witty_comic::Error as E;
        let status = match e {
            E::NoSuchPage => 404,
            E::PageTooBig => 413,
            E::NoSpace | E::Unavailable | E::TimedOut | E::Cancelled => 503,
            _ => 422,
        };
        Self::new(status, e.code(), e.to_string())
    }
}

impl From<witty_comic::store::Error> for Fail {
    fn from(e: witty_comic::store::Error) -> Self {
        use witty_comic::store::Error as E;
        match e {
            E::NotFound => Fail::not_found(),
            E::TooMany => {
                let most = witty_comic::store::MAX_ANNOTATIONS;
                Fail::new(409, "COMICS409", format!("a comic holds at most {most} annotations of one person"))
            }
            e => Fail::failed(e),
        }
    }
}

impl From<witty_comic::store::Refused> for Fail {
    fn from(r: witty_comic::store::Refused) -> Self {
        match r {
            witty_comic::store::Refused::Bad(why) => Fail::bad(why),
            witty_comic::store::Refused::TooLarge(why) => Fail::new(413, "COMICS413", why),
        }
    }
}

impl From<witty_comic::Error> for Fail {
    fn from(e: witty_comic::Error) -> Self {
        Self::from_comic(e)
    }
}

impl From<Fail> for Problem {
    fn from(f: Fail) -> Self {
        Problem::new(f.status, f.code, &f.message, "")
    }
}

impl IntoResponse for Fail {
    fn into_response(self) -> Response {
        let title = if self.code == "WM4016" { "Not for this kind of book" } else { self.message.as_str() };
        let body = serde_json::json!({
            "title": title,
            "status": self.status,
            "detail": self.message,
            "code": self.code,
            "error": self.message,
        });
        let status = witty::web::StatusCode::from_u16(self.status).unwrap_or(witty::web::StatusCode::INTERNAL_SERVER_ERROR);
        let headers = [(witty::web::header::CONTENT_TYPE, "application/problem+json"), (witty::web::header::CACHE_CONTROL, "no-store")];
        (status, headers, body.to_string()).into_response()
    }
}

/// Who is asking, as the server said.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Who {
    /// The account's id, as the server names it.
    pub id: String,
    /// Its name.
    pub name: String,
}

/// Who is asking, from what the host said with the call.
pub fn who(cx: &witty::Cx) -> Result<Who, Fail> {
    who_of(cx.person())
}

/// [`who`], for a person the host named. A profile that may not read is given nothing, as on the shelf.
pub fn who_of(person: Option<&witty::module::Person>) -> Result<Who, Fail> {
    let p = person.filter(|p| !p.id.is_empty()).ok_or_else(|| Fail::new(401, "COMICS401", "sign in first"))?;
    if p.kinds_off.contains(&witty::module::PersonKindsOff::Read) {
        return Err(Fail::not_found());
    }
    Ok(Who { id: p.id.clone(), name: p.name.clone() })
}

#[cfg(test)]
mod who_tests {
    use super::*;

    #[test]
    fn a_profile_that_may_not_read_is_refused() {
        let person = |off: serde_json::Value| {
            serde_json::from_value::<witty::module::Person>(
                serde_json::json!({"id": "7", "name": "A", "admin": false, "limited": true, "kindsOff": off}),
            )
            .unwrap()
        };
        assert_eq!(who_of(None).unwrap_err().status, 401);
        assert_eq!(who_of(Some(&person(serde_json::json!(["read"])))).unwrap_err().status, 404);
        assert_eq!(who_of(Some(&person(serde_json::json!(["game"])))).unwrap().id, "7");
    }
}
