// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

use crate::error::{Error, Result};
use std::io::{Read, Write};
use std::process::{Child, Command, ExitStatus, Stdio};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread;
use std::time::{Duration, Instant};

/// Says whoever is waiting for some work isn't any more. Clones share one flag.
#[derive(Clone, Default, Debug)]
pub struct Cancel(Arc<AtomicBool>);

impl Cancel {
    /// A token that isn't cancelled.
    pub fn new() -> Self {
        Self::default()
    }
    /// Cancels this token and every clone of it.
    pub fn cancel(&self) {
        self.0.store(true, Ordering::SeqCst);
    }
    /// Whether it was cancelled.
    pub fn is_cancelled(&self) -> bool {
        self.0.load(Ordering::SeqCst)
    }
}

/// What a bounded child produced.
pub(crate) struct Finished {
    pub status: ExitStatus,
    pub stdout: Vec<u8>,
}

/// The most a child may print: more is cut off, and a child that prints that much is not
/// answering sensibly anyway.
pub(crate) const MAX_OUTPUT: u64 = 64 << 20;

/// How often a waiting parent looks at its clock and its token.
const POLL: Duration = Duration::from_millis(20);

/// Runs a program to its end, with output collected (stderr dropped), killing it when `timeout`
/// passes or `cancel` is cancelled. `stdin` is written and then kept open until the program
/// ends, which is how a child knows its parent is still there.
pub(crate) fn run_bounded(mut cmd: Command, stdin: Option<&[u8]>, timeout: Duration, cancel: &Cancel) -> Result<Finished> {
    cmd.stdin(if stdin.is_some() { Stdio::piped() } else { Stdio::null() }).stdout(Stdio::piped()).stderr(Stdio::null());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
    }
    let mut child = cmd.spawn().map_err(|_| Error::Unavailable)?;
    let mut held_stdin = child.stdin.take();
    if let (Some(data), Some(pipe)) = (stdin, held_stdin.as_mut())
        && (pipe.write_all(data).is_err() || pipe.flush().is_err())
    {
        kill(&mut child);
        return Err(Error::WorkerGone);
    }
    let Some(mut out) = child.stdout.take() else {
        kill(&mut child);
        return Err(Error::Unavailable);
    };
    let reader = thread::spawn(move || {
        let mut b = Vec::new();
        let _ = (&mut out).take(MAX_OUTPUT).read_to_end(&mut b);
        b
    });
    let deadline = Instant::now() + timeout;
    let mut stopped: Option<Error> = None;
    let status = loop {
        match child.try_wait() {
            Ok(Some(s)) => break Some(s),
            Ok(None) => {}
            Err(_) => break None,
        }
        if cancel.is_cancelled() {
            stopped = Some(Error::Cancelled);
        } else if Instant::now() >= deadline {
            stopped = Some(Error::TimedOut);
        }
        if stopped.is_some() {
            kill(&mut child);
            break child.wait().ok();
        }
        thread::sleep(POLL);
    };
    drop(held_stdin);
    if let Some(e) = stopped {
        // A program the child started may still hold the pipe: the reader is left to end on its own.
        return Err(e);
    }
    let stdout = reader.join().unwrap_or_default();
    match status {
        Some(status) => Ok(Finished { status, stdout }),
        None => Err(Error::WorkerGone),
    }
}

fn kill(child: &mut Child) {
    let _ = child.kill();
    let _ = child.wait();
}
