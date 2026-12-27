//! Folders we can't change, found before a delete removes anything.
//!
//! Taking an item out of a folder needs write access to that folder, so a permanent delete stops at the
//! first non-empty folder without it, with every file it met before already gone. The delete preview
//! asks about each such folder, and the local walker asks again right before it removes anything
//! ([`refuse_unwritable_folders`]), so the delete refuses whole.
//!
//! The trash asks the same question about the item itself: moving a folder to another parent rewrites
//! its `..` entry, which needs write access to the folder (`trash/platform/macos/mod.rs`).

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

use crate::state::FileInfo;
use crate::types::{BlockedDeleteSource, FolderWriteBlock, WriteOperationError};
use crate::validation::folder_write_refusal;

/// What the rule looks at, as plain values, so it's testable without a second account on the machine.
#[derive(Debug, Clone, Copy)]
pub(crate) struct FolderFacts {
    /// A real folder, ❌ not a link to one.
    pub is_dir: bool,
    /// The code `access(W_OK)` refused with, `None` where it allowed.
    pub refused: Option<i32>,
    /// Our own account owns it.
    pub ours: bool,
}

/// Why nothing can be taken out of a folder, or `None` for one that takes changes.
///
/// ❗ Only a permission refusal (`EACCES`) is the owner's or the mode's doing. A locked folder answers
/// `EPERM` and a read-only disk `EROFS`, and each has a refusal of its own that says more.
pub(crate) fn write_block(facts: FolderFacts) -> Option<FolderWriteBlock> {
    const EACCES: i32 = 13;
    if !facts.is_dir || facts.refused != Some(EACCES) {
        return None;
    }
    Some(if facts.ours {
        FolderWriteBlock::ReadOnly
    } else {
        FolderWriteBlock::OwnedByAnotherUser
    })
}

/// [`write_block`] of the folder at `path`, links not followed. `None` on Windows, where a folder's own
/// permissions don't decide a delete in it (`local_disk::is_ours`), so refusing by them would stop deletes
/// that work. Blocking.
pub(crate) fn write_block_at(path: &Path) -> Option<FolderWriteBlock> {
    // Nearly every folder ends here, on one `access`.
    let refused = folder_write_refusal(path)?;
    let meta = cmdr_fs::disk::symlink_metadata(path).ok()?;
    write_block(FolderFacts {
        is_dir: meta.is_dir(),
        refused: Some(refused),
        ours: crate::local_disk::is_ours(path)?,
    })
}

/// The `sources` a delete of `files` and `dirs` (a finished walk of them) couldn't remove whole, in the
/// order given. An empty folder never counts: its parent removes it. One `access` per non-empty folder.
/// `should_stop` ends it early with what it has, for a caller that then checks its own cancel.
pub(crate) fn blocked_sources(
    sources: &[PathBuf],
    files: &[FileInfo],
    dirs: &[PathBuf],
    block_at: &dyn Fn(&Path) -> Option<FolderWriteBlock>,
    should_stop: &dyn Fn() -> bool,
) -> Vec<BlockedDeleteSource> {
    let picked: HashSet<&Path> = sources.iter().map(PathBuf::as_path).collect();
    let mut blocked: HashMap<&Path, FolderWriteBlock> = HashMap::new();
    let mut asked: HashSet<&Path> = HashSet::new();
    let items = files
        .iter()
        .map(|file| file.path.as_path())
        .chain(dirs.iter().map(PathBuf::as_path));
    for item in items {
        let Some(folder) = item.parent() else { continue };
        if !asked.insert(folder) {
            continue;
        }
        // The folder a picked item sits in isn't part of the delete.
        let Some(source) = folder.ancestors().find(|above| picked.contains(above)) else {
            continue;
        };
        if should_stop() {
            break;
        }
        let Some(block) = block_at(folder) else { continue };
        // Another owner's folder outweighs a read-only one: turning on write access alone wouldn't help.
        let known = blocked.entry(source).or_insert(block);
        if block == FolderWriteBlock::OwnedByAnotherUser {
            *known = block;
        }
    }
    sources
        .iter()
        .filter_map(|source| {
            blocked.get(source.as_path()).map(|block| BlockedDeleteSource {
                path: crate::wire_paths::engine_text(source),
                block: *block,
            })
        })
        .collect()
}

/// Refuses a delete that would stop partway at a folder we can't change, while everything is still
/// there. Asked right before the first removal: a preview's answer can be minutes old.
pub(super) fn refuse_unwritable_folders(
    sources: &[PathBuf],
    files: &[FileInfo],
    dirs: &[PathBuf],
    should_stop: &dyn Fn() -> bool,
) -> Result<(), WriteOperationError> {
    let blocked = blocked_sources(sources, files, dirs, &write_block_at, should_stop);
    // The caller's own loop ends it, as the cancel it is.
    if should_stop() {
        return Ok(());
    }
    let owned_elsewhere = |one: &&BlockedDeleteSource| one.block == FolderWriteBlock::OwnedByAnotherUser;
    // The item the message can name: one of the kind it leads with.
    let Some(first) = blocked.iter().find(owned_elsewhere).or_else(|| blocked.first()) else {
        return Ok(());
    };
    let owned_by_another_user = blocked.iter().filter(owned_elsewhere).count();
    Err(WriteOperationError::FoldersNotWritable {
        path: first.path.clone(),
        item_count: sources.len(),
        owned_by_another_user,
        read_only: blocked.len() - owned_by_another_user,
    })
}

#[cfg(test)]
#[path = "unwritable_folders_tests.rs"]
mod tests;
