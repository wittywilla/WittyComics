// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! The worker on its own: lists and unpacks hostile archives for a program that doesn't carry
//! the worker in its own `main`. Started with `--witty-comic-worker list` or `unpack`.

use std::process::ExitCode;

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().collect();
    if witty_comic::worker::is_worker(&args) {
        return witty_comic::worker::run(&args);
    }
    ExitCode::from(2)
}
