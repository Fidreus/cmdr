//! The one key rule for per-source data a start is handed (the source binding,
//! `ExpectedSources`, and the per-source transfer names, `TransferLeaves`): keyed by
//! the source's APP path as the start files it, so the caller (Ask Cmdr's approval
//! bridge, a bulk rename) names its sources typed and never spells them as
//! `std::path`.
//!
//! The engine's bodies hold a source one of two ways, and each finds its key:
//!
//! - **Typed** (the volume engines): looked up by [`key`] of the path, as is.
//! - **In the start's `std::path` spelling** (the local engines, which the start
//!   hands `wire_paths::start_native` values): looked up through [`native_key`], the
//!   start's own way back (`wire_paths::engine_app`). Lossless, so it names exactly
//!   the key the start's crossing came from.
//!
//! [`native_of`] is the other direction, for a check that compares the keys against
//! sources in that spelling (`leaf_validation.rs`) or re-roots them with the sources
//! (`TransferLeaves::rebased`). A key with no native spelling names no native source, so
//! both answer `None` for it.

use std::path::{Path, PathBuf};

use cmdr_fs::app_path::{AppPath, AppPathBuf};

/// The key a per-source map files `path` under: the path as the start files it
/// (`wire_paths::start_key`: its canonical twin, since `x/link/` names the link).
pub(crate) fn key(path: &AppPath) -> AppPathBuf {
    crate::wire_paths::start_key(path)
}

/// The key of a source a body holds in the start's `std::path` spelling; `None` for one
/// with no app reading (empty, a `..`), which no start crossed.
pub(crate) fn native_key(source: &Path) -> Option<AppPathBuf> {
    crate::wire_paths::engine_app(source).ok()
}

/// A key in the start's `std::path` spelling, as the native bodies hold their sources;
/// `None` for one with no native spelling here.
pub(crate) fn native_of(key: &AppPath) -> Option<PathBuf> {
    crate::wire_paths::start_native(key).ok()
}
