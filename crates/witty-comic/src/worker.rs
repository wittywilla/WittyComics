// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! The child process that reads hostile archives.
//!
//! Decoders can be made to panic, or to ask for enormous amounts of memory, by a crafted header,
//! and neither may take the module down. So listing and unpacking an archive of RAR, 7-Zip, TAR
//! or compressed-file kind runs in a short-lived copy of the module's own program, started with
//! [`WORKER_ARG`]. A module's `main` does:
//!
//! ```no_run
//! fn main() -> std::process::ExitCode {
//!     let args: Vec<String> = std::env::args().collect();
//!     if witty_comic::worker::is_worker(&args) {
//!         return witty_comic::worker::run(&args);
//!     }
//!     // ... the module
//!     std::process::ExitCode::SUCCESS
//! }
//! ```
//!
//! The child confines itself (no new privileges and a memory limit on Linux; a job object that
//! ends with it, at a lower priority, on Windows), reads one request on its standard input and
//! prints the answer. The parent treats those lines as untrusted too. The parent keeps the pipe
//! open: its end tells the child nobody is waiting any more.

use crate::archive::{Listing, Want, Written, list_path, unpack_path};
use crate::error::{Error, Result};
use crate::proc::{Cancel, run_bounded};
use crate::{FULL_LIST_TIMEOUT, LIST_TIMEOUT, MAX_ENTRIES};
use std::collections::HashSet;
use std::io::{BufRead, BufReader, Write};
use std::path::Path;
use std::process::Command;
use std::time::Duration;

/// The argument that makes a program a worker. The module's `main` calls [`is_worker`].
pub const WORKER_ARG: &str = "--witty-comic-worker";

/// Whether a program was started as a worker: `args` is `std::env::args()` collected.
pub fn is_worker(args: &[String]) -> bool {
    args.len() == 3 && args[1] == WORKER_ARG
}

const MODE_LIST: &str = "list";
const MODE_UNPACK: &str = "unpack";
const MODE_DJVU_PAGES: &str = "djvu-pages";
const MODE_DJVU_DRAW: &str = "djvu-draw";
const MODE_DJVU_SIZES: &str = "djvu-sizes";

fn esc(s: &str) -> String {
    let mut o = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '\\' => o.push_str("\\\\"),
            '\n' => o.push_str("\\n"),
            '\r' => o.push_str("\\r"),
            '\t' => o.push_str("\\t"),
            c => o.push(c),
        }
    }
    o
}

fn unesc(s: &str) -> String {
    let mut o = String::with_capacity(s.len());
    let mut it = s.chars();
    while let Some(c) = it.next() {
        if c != '\\' {
            o.push(c);
            continue;
        }
        match it.next() {
            Some('n') => o.push('\n'),
            Some('r') => o.push('\r'),
            Some('t') => o.push('\t'),
            Some(c) => o.push(c),
            None => {}
        }
    }
    o
}

/// The worker's whole life: `args` is `std::env::args()` collected, and the result is the exit
/// code to end the program with.
pub fn run(args: &[String]) -> std::process::ExitCode {
    std::process::ExitCode::from(run_code(args))
}

fn run_code(args: &[String]) -> u8 {
    let Some(mode) = args.get(2) else { return 2 };
    confine();
    let mut input = BufReader::with_capacity(1 << 16, std::io::stdin());
    let mut line = || -> Option<String> {
        let mut s = String::new();
        match input.read_line(&mut s) {
            Ok(0) | Err(_) => None,
            Ok(_) => Some(s.trim_end_matches(['\n', '\r']).to_string()),
        }
    };
    let out = std::io::stdout();
    let mut out = out.lock();
    match mode.as_str() {
        MODE_LIST => {
            let (Some(path), Some(budget)) = (line(), line()) else { return 1 };
            watch_parent();
            match list_path(Path::new(&unesc(&path)), budget.parse().unwrap_or(0)) {
                Ok(l) => {
                    for e in &l.entries {
                        let size = e.size.map_or("-".to_string(), |s| s.to_string());
                        let _ = writeln!(out, "E\t{size}\t{}\t{}", e.crc, esc(&e.name));
                    }
                    if l.partial {
                        let _ = writeln!(out, "PARTIAL");
                    }
                    let _ = writeln!(out, "OK");
                    0
                }
                Err(e) => {
                    let _ = writeln!(out, "ERR {}", e.code());
                    1
                }
            }
        }
        MODE_UNPACK => {
            let (Some(path), Some(dst), Some(limit), Some(count)) = (line(), line(), line(), line()) else { return 1 };
            let mut want = Vec::new();
            for _ in 0..count.parse::<usize>().unwrap_or(0).min(MAX_ENTRIES) {
                let Some(l) = line() else { return 1 };
                let Some((n, o)) = l.split_once('\t') else { return 1 };
                want.push(Want { name: unesc(n), out: unesc(o) });
            }
            watch_parent();
            match unpack_path(Path::new(&unesc(&path)), Path::new(&unesc(&dst)), &want, limit.parse().unwrap_or(0)) {
                Ok(written) => {
                    for w in &written {
                        let _ = writeln!(out, "W\t{}\t{}", w.size, esc(&w.out));
                    }
                    let _ = writeln!(out, "OK");
                    0
                }
                Err(e) => {
                    let _ = writeln!(out, "ERR {}", e.code());
                    1
                }
            }
        }
        MODE_DJVU_PAGES => {
            let Some(path) = line() else { return 1 };
            watch_parent();
            match crate::djvu::count_pages(Path::new(&unesc(&path))) {
                Ok(n) => {
                    let _ = writeln!(out, "N\t{n}\nOK");
                    0
                }
                Err(e) => {
                    let _ = writeln!(out, "ERR {}", e.code());
                    1
                }
            }
        }
        MODE_DJVU_SIZES => {
            let Some(path) = line() else { return 1 };
            watch_parent();
            match crate::djvu::measure_pages(Path::new(&unesc(&path))) {
                Ok(sizes) => {
                    for (w, h) in sizes {
                        let _ = writeln!(out, "S\t{w}\t{h}");
                    }
                    let _ = writeln!(out, "OK");
                    0
                }
                Err(e) => {
                    let _ = writeln!(out, "ERR {}", e.code());
                    1
                }
            }
        }
        MODE_DJVU_DRAW => {
            let (Some(path), Some(page), Some(dst)) = (line(), line(), line()) else { return 1 };
            let Ok(page) = page.parse() else { return 1 };
            watch_parent();
            match crate::djvu::draw_page(Path::new(&unesc(&path)), page, Path::new(&unesc(&dst))) {
                Ok(()) => {
                    let _ = writeln!(out, "OK");
                    0
                }
                Err(e) => {
                    let _ = writeln!(out, "ERR {}", e.code());
                    1
                }
            }
        }
        _ => 2,
    }
}

/// The parent keeps its end of the standard input open: when it closes, nobody is waiting any
/// more, and the child ends (on the platforms with no other way to say so).
fn watch_parent() {
    std::thread::spawn(|| {
        let mut sink = std::io::sink();
        let _ = std::io::copy(&mut std::io::stdin().lock(), &mut sink);
        std::process::exit(1);
    });
}

#[cfg(unix)]
fn confine() {
    #[cfg(any(target_os = "linux", target_os = "android"))]
    {
        // Nothing this process runs can gain privileges, and no more memory than is needed
        // for the biggest 7-Zip dictionary is its to take.
        let _ = rustix::thread::set_no_new_privs(true);
        let bytes = crate::WORKER_MEMORY_MB << 20;
        let _ = rustix::process::setrlimit(
            rustix::process::Resource::As,
            rustix::process::Rlimit { current: Some(bytes), maximum: Some(bytes) },
        );
    }
}

#[cfg(windows)]
fn confine() {
    use win32job::{Job, PriorityClass};
    // A job that ends this process with its handle, at a lower priority. The handle is kept
    // until the process ends.
    if let Ok(job) = Job::create() {
        if let Ok(mut info) = job.query_extended_limit_info() {
            info.limit_kill_on_job_close();
            info.limit_priority_class(PriorityClass::BelowNormal);
            let _ = job.set_extended_limit_info(&info);
        }
        let _ = job.assign_current_process();
        std::mem::forget(job);
    }
}

#[cfg(not(any(unix, windows)))]
fn confine() {}

fn command(exe: &Path, mode: &str) -> Command {
    let mut cmd = Command::new(exe);
    cmd.arg(WORKER_ARG).arg(mode).env_clear();
    #[cfg(windows)]
    if let Some(root) = std::env::var_os("SystemRoot") {
        cmd.env("SystemRoot", root);
    }
    cmd
}

/// What a worker printed, parsed.
struct Answer {
    ok: bool,
    code: Option<String>,
    lines: Vec<String>,
}

fn ask(exe: &Path, mode: &str, request: &str, timeout: Duration, cancel: &Cancel) -> Result<Answer> {
    let done = run_bounded(command(exe, mode), Some(request.as_bytes()), timeout, cancel)?;
    let text = String::from_utf8_lossy(&done.stdout);
    let mut a = Answer { ok: false, code: None, lines: Vec::new() };
    for l in text.lines() {
        if l == "OK" {
            a.ok = true;
        } else if let Some(c) = l.strip_prefix("ERR ") {
            a.code = Some(c.to_string());
        } else {
            a.lines.push(l.to_string());
        }
    }
    if let Some(code) = &a.code {
        return Err(Error::from_code(code));
    }
    if !a.ok || !done.status.success() {
        return Err(Error::WorkerGone);
    }
    Ok(a)
}

/// Reads an archive's headers in a child. `budget` is as for [`list_path`]; 0 reads them all,
/// which may take as long as [`FULL_LIST_TIMEOUT`].
pub fn list_in_child(exe: &Path, path: &Path, budget: u64, cancel: &Cancel) -> Result<Listing> {
    let request = format!("{}\n{budget}\n", esc(&path.to_string_lossy()));
    let timeout = if budget > 0 { LIST_TIMEOUT } else { FULL_LIST_TIMEOUT };
    let a = ask(exe, MODE_LIST, &request, timeout, cancel)?;
    let mut l = Listing::default();
    for line in &a.lines {
        if line == "PARTIAL" {
            l.partial = true;
        } else if let Some(rest) = line.strip_prefix("E\t") {
            let mut f = rest.splitn(3, '\t');
            let (Some(size), Some(crc), Some(name)) = (f.next(), f.next(), f.next()) else { continue };
            l.entries.push(crate::archive::Entry { name: unesc(name), size: size.parse().ok(), crc: crc.parse().unwrap_or(0) });
        }
    }
    l.check()?;
    Ok(l)
}

/// Takes files out of an archive in a child, writing no more than `limit` bytes, and killing the
/// child after `timeout` or when `cancel` says so.
pub fn unpack_in_child(
    exe: &Path,
    path: &Path,
    dst: &Path,
    want: &[Want],
    limit: u64,
    timeout: Duration,
    cancel: &Cancel,
) -> Result<Vec<Written>> {
    if want.is_empty() {
        return Ok(Vec::new());
    }
    let mut request = format!("{}\n{}\n{limit}\n{}\n", esc(&path.to_string_lossy()), esc(&dst.to_string_lossy()), want.len());
    for w in want {
        request.push_str(&format!("{}\t{}\n", esc(&w.name), esc(&w.out)));
    }
    let a = ask(exe, MODE_UNPACK, &request, timeout, cancel)?;
    let outs: HashSet<&str> = want.iter().map(|w| w.out.as_str()).collect();
    let mut written = Vec::new();
    for line in &a.lines {
        if let Some(rest) = line.strip_prefix("W\t")
            && let Some((size, out)) = rest.split_once('\t')
        {
            let out = unesc(out);
            if !outs.contains(out.as_str()) {
                return Err(Error::Unsafe);
            }
            written.push(Written { out, size: size.parse().unwrap_or(0) });
        }
    }
    if written.len() != want.len() {
        return Err(Error::Damaged);
    }
    Ok(written)
}

/// Counts a DjVu book's pages in a child.
pub(crate) fn count_djvu_in_child(exe: &Path, path: &Path, cancel: &Cancel) -> Result<usize> {
    let request = format!("{}\n", esc(&path.to_string_lossy()));
    let a = ask(exe, MODE_DJVU_PAGES, &request, crate::djvu::COUNT_TIMEOUT, cancel)?;
    a.lines.iter().find_map(|l| l.strip_prefix("N\t")?.parse().ok()).ok_or(Error::WorkerGone)
}

/// Measures a DjVu book's pages in a child.
pub(crate) fn measure_djvu_in_child(exe: &Path, path: &Path, cancel: &Cancel) -> Result<Vec<(u32, u32)>> {
    let request = format!("{}\n", esc(&path.to_string_lossy()));
    let a = ask(exe, MODE_DJVU_SIZES, &request, crate::djvu::COUNT_TIMEOUT, cancel)?;
    let side = |l: &str| {
        let (w, h) = l.strip_prefix("S\t")?.split_once('\t')?;
        Some((w.parse().ok()?, h.parse().ok()?))
    };
    a.lines.iter().take(crate::MAX_COMIC_PAGES).map(|l| side(l).ok_or(Error::WorkerGone)).collect()
}

/// Draws one page of a DjVu book into `out` in a child.
pub(crate) fn draw_djvu_in_child(exe: &Path, path: &Path, page: usize, out: &Path, cancel: &Cancel) -> Result<()> {
    let request = format!("{}\n{page}\n{}\n", esc(&path.to_string_lossy()), esc(&out.to_string_lossy()));
    ask(exe, MODE_DJVU_DRAW, &request, crate::djvu::DRAW_TIMEOUT, cancel).map(|_| ())
}
