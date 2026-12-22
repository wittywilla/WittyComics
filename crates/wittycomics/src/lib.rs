// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! What WittyComics does for WittyMediaServer (module API 7), apart from starting: reading comics
//! for the reader view ([`comics`], over the host's ranged reads in [`ranges`]), what the scan asks
//! of it ([`scan`], [`comicinfo`]), and what each person keeps ([`store`], [`state`], [`routes`]).
//! The program that wires them to the SDK is `main.rs`, which is also the child that reads hostile
//! archives.

pub mod comicinfo;
pub mod comics;
pub mod model;
pub mod ranges;
pub mod routes;
pub mod scan;
pub mod state;
pub mod store;

/// Where the module keeps what it can make again (spooled and unpacked comics), in its data
/// folder, outside `db/` and `files/`, which are what a backup takes.
pub const CACHE: &str = "cache";
