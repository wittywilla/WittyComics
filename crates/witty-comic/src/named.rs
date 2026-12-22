// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! What a comic's file name says: "Some Series v02 #013 (2019) (Digital).cbz" is number 13 of volume
//! 2 of Some Series, of 2019. It is what the shelf goes by when the comic has no ComicInfo.xml.

/// What was read from a name. What it doesn't say is empty.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Named {
    /// The name as a title: without its ending, and what is in brackets.
    pub title: String,
    /// The series.
    pub series: String,
    /// The number in it.
    pub number: String,
    /// The volume.
    pub volume: String,
    /// The year in brackets.
    pub year: Option<i64>,
}

/// The endings, the longest first.
const ENDINGS: [&str; 7] = [".cb7.001", ".djvu", ".cbz", ".cbr", ".cb7", ".cbt", ".djv"];
const VOLUME: [&str; 4] = ["volume", "vol.", "vol", "v"];
const NUMBER: [&str; 6] = ["chapter", "ch.", "ch", "c", "no.", "#"];

/// The name without what is in brackets, and the year that was in some.
fn without_brackets(name: &str) -> (String, Option<i64>) {
    let (mut out, mut inside, mut depth, mut year) = (String::new(), String::new(), 0usize, None);
    for c in name.chars() {
        match c {
            '(' | '[' | '{' => {
                depth += 1;
                inside.clear();
            }
            ')' | ']' | '}' if depth > 0 => {
                depth -= 1;
                let y = inside.trim();
                if c == ')' && year.is_none() && y.len() == 4 && y.bytes().all(|b| b.is_ascii_digit()) {
                    year = y.parse().ok().filter(|y| (1901..2100).contains(y));
                }
                out.push(' ');
            }
            _ if depth > 0 => inside.push(c),
            '_' => out.push(' '),
            _ => out.push(c),
        }
    }
    (out.split_whitespace().collect::<Vec<_>>().join(" "), year)
}

/// A number of one to four digits, with a part of up to two more: "007" is 7, "3.5" is 3.5.
fn number(s: &str) -> Option<String> {
    let (whole, part) = s.split_once('.').map_or((s, ""), |(w, p)| (w, p));
    let digits = |s: &str| s.bytes().all(|b| b.is_ascii_digit());
    if whole.is_empty() || whole.len() > 4 || part.len() > 2 || !digits(whole) || !digits(part) || (s.contains('.') && part.is_empty()) {
        return None;
    }
    let whole = whole.trim_start_matches('0');
    let whole = if whole.is_empty() { "0" } else { whole };
    Some(if part.is_empty() { whole.to_owned() } else { format!("{whole}.{part}") })
}

/// A number after one of the words that name one.
fn after(word: &str, names: &[&str]) -> Option<String> {
    let low = word.to_lowercase();
    names.iter().find_map(|n| low.strip_prefix(n).and_then(number))
}

fn trimmed(s: &str) -> String {
    s.trim_matches([' ', '-', '_', '.', ',']).to_owned()
}

/// Reads a comic's path: the name of its file, and its folder's when the file is only numbered.
pub fn parse(path: &str) -> Named {
    let mut parts = path.rsplit(['/', '\\']);
    let file = parts.next().unwrap_or_default();
    let low = file.to_ascii_lowercase();
    let stem = ENDINGS.iter().find(|e| low.ends_with(*e)).map_or(file, |e| &file[..file.len() - e.len()]);
    let (clean, year) = without_brackets(stem);
    let mut named = Named { title: trimmed(&clean), year, ..Default::default() };
    // "Series-003" has its number behind a dash with no blank.
    let words: Vec<&str> = clean
        .split(' ')
        .flat_map(|w| match w.rsplit_once('-') {
            Some((a, b)) if !a.is_empty() && (number(b).is_some() || after(b, &VOLUME).is_some() || after(b, &NUMBER).is_some()) => {
                vec![a, b]
            }
            _ => vec![w],
        })
        .collect();
    // The number ends the name, or a dash and the comic's own title come after it.
    let ends = |i: usize| words.get(i + 1).is_none_or(|w| w.starts_with(['-', '–', '—', ':']));
    let mut head = words.len();
    for i in (0..words.len()).rev().filter(|&i| ends(i)) {
        let before = i.checked_sub(1).map(|j| words[j].to_lowercase()).unwrap_or_default();
        let named_by = |names: &[&str]| names.contains(&before.as_str());
        let volume = after(words[i], &VOLUME).or_else(|| number(words[i]).filter(|_| named_by(&VOLUME)));
        let count = after(words[i], &NUMBER).or_else(|| number(words[i]));
        let from = if named_by(&VOLUME) || named_by(&NUMBER) { i - 1 } else { i };
        match (volume, count) {
            (Some(v), _) => (named.volume, head) = (v, from),
            (_, Some(n)) => (named.number, head) = (n, from),
            _ => continue,
        }
        break;
    }
    if head == words.len() {
        return named; // no number: the name is the title, and says nothing of a series
    }
    // "Series v02 013": the volume before the number.
    if named.volume.is_empty()
        && head > 0
        && let Some(v) = after(words[head - 1], &VOLUME)
    {
        (named.volume, head) = (v, head - 1);
    }
    named.series = trimmed(&words[..head].join(" "));
    if named.series.is_empty() {
        named.series = trimmed(&without_brackets(parts.next().unwrap_or_default()).0);
    }
    if named.series.is_empty() {
        return Named { title: named.title, year: named.year, ..Default::default() };
    }
    let which = if named.number.is_empty() { &named.volume } else { &named.number };
    named.title = format!("{} {which}", named.series);
    named
}

#[cfg(test)]
mod tests {
    use super::*;

    fn of(path: &str) -> (String, String, String, String, Option<i64>) {
        let n = parse(path);
        (n.title, n.series, n.volume, n.number, n.year)
    }

    fn is(title: &str, series: &str, volume: &str, number: &str, year: Option<i64>) -> (String, String, String, String, Option<i64>) {
        (title.into(), series.into(), volume.into(), number.into(), year)
    }

    #[test]
    fn names_say_their_series_number_and_year() {
        assert_eq!(of("a/Made Up 013 (2019) (Digital).cbz"), is("Made Up 13", "Made Up", "", "13", Some(2019)));
        assert_eq!(of("Made_Up_#3.5.cbr"), is("Made Up 3.5", "Made Up", "", "3.5", None));
        assert_eq!(of("Made Up v02 013.cbz"), is("Made Up 13", "Made Up", "2", "13", None));
        assert_eq!(of("Made Up Vol. 4.cb7.001"), is("Made Up 4", "Made Up", "4", "", None));
        assert_eq!(of("Made Up - Chapter 7 - The End.cbz"), is("Made Up 7", "Made Up", "", "7", None));
        assert_eq!(of("Made-Up-003.cbt"), is("Made-Up 3", "Made-Up", "", "3", None));
        assert_eq!(of("Shelf/Made Up/Vol 1.cbz"), is("Made Up 1", "Made Up", "1", "", None));
    }

    #[test]
    fn a_name_without_a_number_is_a_title() {
        assert_eq!(of("One Shot [scan] (1999).cbz"), is("One Shot", "", "", "", Some(1999)));
        assert_eq!(of("12 Nights.djvu"), is("12 Nights", "", "", "", None));
        assert_eq!(of("(1850).cbz"), is("", "", "", "", None));
        assert_eq!(of("7.cbz"), is("7", "", "", "", None));
    }
}
