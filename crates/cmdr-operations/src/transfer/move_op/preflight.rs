//! A local move's pre-flight: the start's one pass over its top-level sources
//! (`crate::preflight`), plus what only a move asks of each, in the same pass.

use std::path::{Path, PathBuf};

use cmdr_fs::metadata::RemovalLock;

use crate::locked_sources::classify_of;
use crate::preflight::{Preflight, SourceEntry, each_source};
use crate::types::{TransferLeaves, WriteOperationError};
use crate::validation::lands_on_itself;

/// One top-level source of a local move, as its pre-flight read it.
#[derive(Debug)]
pub(crate) struct MoveSource {
    pub(crate) entry: SourceEntry,
    /// It already lives where it was asked to go (`validation::lands_on_itself`): a
    /// duplicate that reports itself done, ❌ never a conflict.
    pub(crate) lands_on_itself: bool,
    /// What `rename(2)` would meet on it (`locked_sources.rs`); `Free` for one that
    /// stays put anyway.
    pub(crate) lock: RemovalLock,
}

/// Reads each source once, its landing (one probe of `destination/<leaf>`, which on a
/// fresh destination is a single failed `stat`), and its lock off the same `lstat`.
/// Through `preflight` when the start runs it, so it can be cancelled and reports;
/// `None` for an engine entry point a test drives.
pub(crate) fn gather(
    sources: &[PathBuf],
    destination: &Path,
    leaves: &TransferLeaves,
    preflight: Option<&mut Preflight<'_>>,
) -> Result<Vec<MoveSource>, WriteOperationError> {
    each_source(sources, preflight, |source| {
        let entry = SourceEntry::read(source);
        let lands_on_itself = leaves
            .leaf_of(source)
            // allowed-std-join: the local move engine's native paths
            .is_some_and(|leaf| lands_on_itself(source, &destination.join(leaf)));
        let lock = match entry.lstat() {
            Some(lstat) if !lands_on_itself => classify_of(source, lstat),
            _ => RemovalLock::Free,
        };
        MoveSource {
            entry,
            lands_on_itself,
            lock,
        }
    })
}
