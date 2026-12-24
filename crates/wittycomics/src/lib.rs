// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! What WittyComics does for WittyMediaServer (module API 7), apart from starting: reading comics
//! for the reader view ([`comics`], over the host's ranged reads in [`ranges`]), what the scan asks
//! of it ([`scan`], [`comicinfo`], [`named`]), what each person keeps ([`store`], [`places`], [`state`],
//! [`routes`]), and the pages of the bookshelf ([`shelf`], [`sources`]).
//! The program that wires them to the SDK is `main.rs`, which is also the child that reads hostile
//! archives.

pub mod comics;
pub mod files;
pub mod model;
pub mod noted;
pub mod ranges;
pub mod routes;
pub mod scan;
#[cfg(test)]
mod shelf_tests;
pub mod sources;
pub mod state;
pub mod this;
mod whole;

// Reading, the data model and its storage are the core crate's; the module is what stands between it and the server.
pub use witty_comic::{comicinfo, export, named, places, shelf, store};

/// Where the module keeps what it can make again (spooled and unpacked comics), in its data
/// folder, outside `db/` and `files/`, which are what a backup takes.
pub const CACHE: &str = "cache";
