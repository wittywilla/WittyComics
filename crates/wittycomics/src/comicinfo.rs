// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! `ComicInfo.xml`: what a comic says about itself. It is a flat list of elements with text in
//! them, plus a list of `<Page Image=".." Type=".."/>`; this reads those and nothing else, and
//! never follows an entity, a DOCTYPE or anything outside the file.

use serde_json::{Map, Value, json};

/// The most of a ComicInfo.xml that is read.
pub const MAX_BYTES: u64 = 1 << 20;

/// The most a text field of it may hold, in characters. The summary may be longer than a title.
const MAX_TEXT: usize = 400;
const MAX_SUMMARY: usize = 4000;

/// What a ComicInfo.xml says that a library keeps.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ComicInfo {
    /// `Title`.
    pub title: String,
    /// `Series`.
    pub series: String,
    /// `Number`.
    pub number: String,
    /// `Volume`.
    pub volume: String,
    /// `Year`, when above 0.
    pub year: Option<i64>,
    /// `Writer`.
    pub writer: String,
    /// `Summary`.
    pub summary: String,
    /// `Genre`, split on commas.
    pub genres: Vec<String>,
    /// `AgeRating`, as written.
    pub age_rating: String,
    /// `Manga`, as written.
    pub manga: String,
    /// `Format`, as written.
    pub format: String,
    /// The page (counting from 0) a `<Page Type="FrontCover">` names, if one does.
    pub cover: Option<usize>,
}

/// Decodes the five named entities and numeric references; anything else is left as it is.
fn unescape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut rest = s;
    while let Some(i) = rest.find('&') {
        out.push_str(&rest[..i]);
        rest = &rest[i..];
        let Some(end) = rest.find(';').filter(|&e| e <= 10) else {
            out.push('&');
            rest = &rest[1..];
            continue;
        };
        let name = &rest[1..end];
        let ch = match name {
            "amp" => Some('&'),
            "lt" => Some('<'),
            "gt" => Some('>'),
            "quot" => Some('"'),
            "apos" => Some('\''),
            n if n.starts_with("#x") || n.starts_with("#X") => u32::from_str_radix(&n[2..], 16).ok().and_then(char::from_u32),
            n if n.starts_with('#') => n[1..].parse().ok().and_then(char::from_u32),
            _ => None,
        };
        match ch {
            Some(c) => {
                out.push(c);
                rest = &rest[end + 1..];
            }
            None => {
                out.push('&');
                rest = &rest[1..];
            }
        }
    }
    out.push_str(rest);
    out
}

/// A text, with CDATA taken as it is, entities decoded, and the blanks at its ends trimmed.
fn text(raw: &str, most: usize) -> String {
    let mut out = String::new();
    let mut rest = raw;
    while let Some(i) = rest.find("<![CDATA[") {
        out.push_str(&unescape(&rest[..i]));
        let after = &rest[i + 9..];
        match after.find("]]>") {
            Some(e) => {
                out.push_str(&after[..e]);
                rest = &after[e + 3..];
            }
            None => {
                out.push_str(after);
                rest = "";
            }
        }
    }
    out.push_str(&unescape(rest));
    out.trim().chars().take(most).collect()
}

/// The text of the first element called `name` (any case), if it has any.
fn element(xml: &str, name: &str) -> Option<String> {
    let lower = xml.to_ascii_lowercase();
    let open = format!("<{}", name.to_ascii_lowercase());
    let mut from = 0;
    while let Some(i) = lower[from..].find(&open) {
        let at = from + i + open.len();
        from = at;
        match lower.as_bytes().get(at) {
            Some(b'>') | Some(b'/') | Some(b' ') | Some(b'\t') | Some(b'\r') | Some(b'\n') => {}
            _ => continue,
        }
        let gt = lower[at..].find('>')? + at;
        if lower.as_bytes()[gt - 1] == b'/' {
            return None; // `<Title/>`: there is none
        }
        let close = format!("</{}", name.to_ascii_lowercase());
        let end = lower[gt..].find(&close)? + gt;
        let t = text(&xml[gt + 1..end], if name.eq_ignore_ascii_case("summary") { MAX_SUMMARY } else { MAX_TEXT });
        return (!t.is_empty()).then_some(t);
    }
    None
}

/// The value of an attribute in a tag's text.
fn attr(tag: &str, name: &str) -> Option<String> {
    let lower = tag.to_ascii_lowercase();
    let mut from = 0;
    while let Some(i) = lower[from..].find(&name.to_ascii_lowercase()) {
        let at = from + i;
        from = at + name.len();
        let before_ok = at == 0 || lower.as_bytes()[at - 1].is_ascii_whitespace();
        let after = tag[at + name.len()..].trim_start();
        if !before_ok || !after.starts_with('=') {
            continue;
        }
        let v = after[1..].trim_start();
        let q = v.chars().next().filter(|c| *c == '"' || *c == '\'')?;
        let end = v[1..].find(q)?;
        return Some(unescape(&v[1..1 + end]));
    }
    None
}

/// Reads a ComicInfo.xml. What isn't there is empty; a file that isn't XML at all is empty too.
pub fn parse(bytes: &[u8]) -> ComicInfo {
    let bytes = bytes.strip_prefix(&[0xef, 0xbb, 0xbf]).unwrap_or(bytes);
    let xml = String::from_utf8_lossy(bytes);
    let get = |n: &str| element(&xml, n).unwrap_or_default();
    let mut info = ComicInfo {
        title: get("Title"),
        series: get("Series"),
        number: get("Number"),
        volume: get("Volume"),
        year: get("Year").parse::<i64>().ok().filter(|&y| y > 0),
        writer: get("Writer"),
        summary: get("Summary"),
        genres: get("Genre").split(',').map(str::trim).filter(|g| !g.is_empty()).map(str::to_string).collect(),
        age_rating: get("AgeRating"),
        manga: get("Manga"),
        format: get("Format"),
        cover: None,
    };
    // `<Page Image="0" Type="FrontCover"/>`, in the pages list.
    let lower = xml.to_ascii_lowercase();
    let mut from = 0;
    while let Some(i) = lower[from..].find("<page") {
        let at = from + i + 5;
        from = at;
        if !matches!(lower.as_bytes().get(at), Some(b' ' | b'\t' | b'\r' | b'\n')) {
            continue;
        }
        let Some(gt) = lower[at..].find('>') else { break };
        let tag = &xml[at..at + gt];
        if attr(tag, "Type").is_some_and(|t| t.eq_ignore_ascii_case("FrontCover"))
            && let Some(n) = attr(tag, "Image").and_then(|n| n.trim().parse::<usize>().ok())
        {
            info.cover = Some(n);
            break;
        }
    }
    info
}

impl ComicInfo {
    /// How the comic wants to be read: `rtl` for what says it is manga (as the server's Go did: a
    /// `Manga` that starts with yes), `webtoon` for a web strip, else nothing said.
    pub fn reading(&self) -> Option<&'static str> {
        let m = self.manga.trim().to_ascii_lowercase();
        if m.starts_with("yes") {
            Some("rtl")
        } else if self.format.to_ascii_lowercase().contains("webtoon") {
            Some("webtoon")
        } else {
            None
        }
    }

    /// The title a library shows: the one the file gives, else the series with its number.
    pub fn display_title(&self) -> Option<String> {
        if !self.title.is_empty() {
            return Some(self.title.clone());
        }
        let num = if self.number.is_empty() { &self.volume } else { &self.number };
        (!self.series.is_empty() && !num.is_empty()).then(|| format!("{} {}", self.series, num))
    }

    /// The content rating an age rating stands for (the server's Go table), if it has one.
    pub fn content_rating(&self) -> Option<&'static str> {
        match self.age_rating.trim().to_ascii_lowercase().as_str() {
            "everyone" | "g" => Some("G"),
            "everyone 10+" | "pg" | "kids to adults" => Some("PG"),
            "teen" => Some("PG-13"),
            "mature 17+" | "m" => Some("R"),
            "ma15+" => Some("MA15+"),
            "adults only 18+" | "x18+" | "r18+" => Some("18"),
            _ => None,
        }
    }

    /// What a scan keeps, under the names the server's library uses. Empty things are left out.
    pub fn fields(&self) -> Map<String, Value> {
        let mut m = Map::new();
        let mut put = |k: &str, v: &str| {
            if !v.is_empty() {
                m.insert(k.to_string(), json!(v));
            }
        };
        put("series", &self.series);
        put("number", &self.number);
        put("volume", &self.volume);
        put("writer", &self.writer);
        put("summary", &self.summary);
        if let Some(y) = self.year {
            m.insert("year".into(), json!(y));
        }
        if let Some(r) = self.reading() {
            m.insert("reading".into(), json!(r));
        }
        if let Some(r) = self.content_rating() {
            m.insert("contentRating".into(), json!(r));
        }
        if !self.genres.is_empty() {
            m.insert("genres".into(), json!(self.genres));
        }
        m
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const XML: &str = r#"<?xml version="1.0" encoding="utf-8"?>
<ComicInfo xmlns:xsi="http://www.w3.org/2001/XMLSchema-instance">
  <Title>Made &amp; Up</Title>
  <Series>Test Series</Series>
  <SeriesGroup>not this one</SeriesGroup>
  <Number>12</Number>
  <Volume>3</Volume>
  <Year>2021</Year>
  <Writer><![CDATA[A. Writer]]></Writer>
  <Summary>One &lt;two&gt; &#65;&#x42;</Summary>
  <Genre>Action, Comedy,, </Genre>
  <AgeRating>Teen</AgeRating>
  <Manga>YesAndRightToLeft</Manga>
  <Pages>
    <Page Image="0" Type="Story" />
    <Page Image="1" Type="FrontCover" ImageSize="10"/>
  </Pages>
</ComicInfo>"#;

    #[test]
    fn reads_what_a_library_keeps() {
        let i = parse(XML.as_bytes());
        assert_eq!((i.title.as_str(), i.series.as_str(), i.number.as_str(), i.volume.as_str()), ("Made & Up", "Test Series", "12", "3"));
        assert_eq!((i.year, i.writer.as_str(), i.summary.as_str()), (Some(2021), "A. Writer", "One <two> AB"));
        assert_eq!(i.genres, ["Action", "Comedy"]);
        assert_eq!((i.reading(), i.content_rating(), i.cover), (Some("rtl"), Some("PG-13"), Some(1)));
        let f = i.fields();
        for (k, v) in [
            ("series", json!("Test Series")),
            ("number", json!("12")),
            ("year", json!(2021)),
            ("reading", json!("rtl")),
            ("writer", json!("A. Writer")),
        ] {
            assert_eq!(f[k], v, "{k}");
        }
    }

    #[test]
    fn what_is_missing_stays_missing() {
        let i = parse(b"<ComicInfo><Title/><Year>0</Year><Manga>No</Manga></ComicInfo>");
        // "No" is kept as it was said, and says nothing about how to read.
        assert_eq!(i, ComicInfo { manga: "No".into(), ..ComicInfo::default() });
        assert!(i.fields().is_empty() && i.reading().is_none());
        assert_eq!(parse(b"not xml at all"), ComicInfo::default());
        assert_eq!(parse(b"").reading(), None);
        // The server's Go took a Manga that starts with yes for right to left.
        assert_eq!(parse(b"<ComicInfo><Manga>Yes</Manga></ComicInfo>").reading(), Some("rtl"));
        assert_eq!(parse(b"<ComicInfo><Format>Webtoon</Format></ComicInfo>").reading(), Some("webtoon"));
    }

    #[test]
    fn the_title_is_the_files_or_the_series_and_number() {
        assert_eq!(parse(XML.as_bytes()).display_title().as_deref(), Some("Made & Up"));
        assert_eq!(parse(b"<ComicInfo><Series>S</Series><Number>4</Number></ComicInfo>").display_title().as_deref(), Some("S 4"));
        assert_eq!(parse(b"<ComicInfo><Series>S</Series><Volume>2</Volume></ComicInfo>").display_title().as_deref(), Some("S 2"));
        assert_eq!(parse(b"<ComicInfo><Series>S</Series></ComicInfo>").display_title(), None);
    }

    #[test]
    fn age_ratings_become_content_ratings() {
        let r = |a: &str| parse(format!("<ComicInfo><AgeRating> {a} </AgeRating></ComicInfo>").as_bytes()).content_rating();
        for (a, want) in [
            ("Everyone", Some("G")),
            ("EVERYONE 10+", Some("PG")),
            ("Teen", Some("PG-13")),
            ("Mature 17+", Some("R")),
            ("M", Some("R")),
            ("MA15+", Some("MA15+")),
            ("Adults Only 18+", Some("18")),
            ("X18+", Some("18")),
            ("R18+", Some("18")),
            ("Unknown", None),
        ] {
            assert_eq!(r(a), want, "{a}");
        }
    }

    #[test]
    fn long_texts_and_odd_bytes_are_cut_not_trusted() {
        let long = format!("<ComicInfo><Title>{}</Title></ComicInfo>", "x".repeat(10_000));
        assert_eq!(parse(long.as_bytes()).title.chars().count(), 400);
        let bom = [&[0xef, 0xbb, 0xbf][..], b"<ComicInfo><Title>T</Title></ComicInfo>"].concat();
        assert_eq!(parse(&bom).title, "T");
        assert_eq!(parse(&[0xff, 0xfe, b'<', 0]).title, "");
    }
}
