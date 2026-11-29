//! One decode pass for several top-level FILES of one SEQUENTIAL archive (a
//! compressed tar, 7z, cab, or RAR), where reading each through its own
//! `open_read_stream` re-decodes the archive's prefix per file: F5 on twenty
//! files of a solid archive would decode its group twenty times.
//!
//! The drivers still run each file as its own top-level source (its conflict,
//! skip, rename, landing, journal row, and outcome are exactly a one-file copy's);
//! only where its bytes come from changes. The batch opens ONE one-pass extract
//! over every batched file, lazily on the first one asked for, and hands each
//! file's first attempt the member stream it yields ([`SequentialBatch::take`]),
//! draining members nobody asks for. Anything it can't hand out, the file reads
//! the usual way, so the batch can only make a copy cheaper, ❌ never fail one:
//!
//! - a retry or an outage's rerun (each path is taken once),
//! - a file the stream already passed (the driver asked out of archive order),
//! - every file once the extract refused or failed (the per-file read then
//!   reports that file's own error, typed).
//!
//! A folder source keeps its own one-pass (`sequential_extract.rs`), and a lone
//! file is its own single decode, so the batch forms only for two or more files
//! of known length (`volume/DETAILS.md` § "One-pass sequential extract").

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use cmdr_fs::app_path::{AppPath, AppPathBuf};
use cmdr_fs::log_error::LogError;
use cmdr_fs::volume::{SequentialExtract, Volume, VolumeReadStream};

use super::preflight::SourceHint;

/// The one-pass read behind several top-level file sources of one copy.
pub(super) struct SequentialBatch {
    source_volume: Arc<dyn Volume>,
    /// Every batched file, in the order the extract is asked for them.
    files: Vec<AppPathBuf>,
    pass: tokio::sync::Mutex<Pass>,
}

/// Where the one pass is.
struct Pass {
    /// The batched files nobody has asked for yet.
    unasked: HashSet<AppPathBuf>,
    extract: Extract,
}

enum Extract {
    NotOpened,
    Open(Box<dyn SequentialExtract>),
    /// It ended, refused, or failed: every file left reads the usual way.
    Spent,
}

impl SequentialBatch {
    /// The batch for `sources`, or `None` when it wouldn't save a decode: fewer
    /// than two FILE sources of known length (per their `hints`) on a
    /// sequential source.
    pub(super) fn for_sources(
        source_volume: &Arc<dyn Volume>,
        sources: &[AppPathBuf],
        hints: &HashMap<AppPathBuf, SourceHint>,
    ) -> Option<Arc<Self>> {
        // A missing hint is unknown, ❌ never "a file": it keeps its own read.
        let files: Vec<AppPathBuf> = sources
            .iter()
            .filter(|path| hints.get(*path).is_some_and(|h| !h.is_directory && h.size.is_some()))
            .filter(|path| source_volume.extraction_is_sequential(path))
            .cloned()
            .collect();
        (files.len() >= 2).then(|| {
            Arc::new(Self {
                source_volume: Arc::clone(source_volume),
                pass: tokio::sync::Mutex::new(Pass {
                    unasked: files.iter().cloned().collect(),
                    extract: Extract::NotOpened,
                }),
                files,
            })
        })
    }

    /// `path`'s bytes from the one pass, or `None` when the file should read the
    /// usual way: it isn't batched, it was asked for before (a retry), the pass
    /// already went by it, or the pass is spent. Drains the members before it
    /// that nobody asked for yet; they'll read the usual way.
    pub(super) async fn take(&self, path: &AppPath) -> Option<Box<dyn VolumeReadStream>> {
        let mut pass = self.pass.lock().await;
        if !pass.unasked.remove(path) {
            return None;
        }
        if matches!(pass.extract, Extract::NotOpened) {
            pass.extract = match self.source_volume.open_sequential_extract(&self.files).await {
                Ok(extract) => Extract::Open(extract),
                Err(e) => {
                    log::debug!(target: "transfer", "One pass over the selected files refused, so each reads alone: {}", LogError(&e));
                    Extract::Spent
                }
            };
        }
        let Extract::Open(extract) = &mut pass.extract else {
            return None;
        };
        loop {
            match extract.next_file().await {
                Ok(Some(file)) if *file.source_path == *path => return Some(extract.current_stream()),
                // Passed on the way: a later ask for it reads alone.
                Ok(Some(_)) => {}
                Ok(None) => break,
                Err(e) => {
                    log::debug!(target: "transfer", "One pass over the selected files stopped, so the rest read alone: {}", LogError(&e));
                    break;
                }
            }
        }
        pass.extract = Extract::Spent;
        None
    }
}

/// Through a whole copy: a folder and a multi-file selection decode in one pass.
#[cfg(test)]
#[path = "copy_sequential_batch_tests.rs"]
mod copy_tests;
#[cfg(test)]
#[path = "sequential_batch_tests.rs"]
mod tests;
