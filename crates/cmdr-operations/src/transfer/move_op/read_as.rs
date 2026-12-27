//! How an original looked right before a staged move read it: what the source sweep goes by
//! (`source_sweep.rs`), and what an undo knows the original by when the move left it standing.

use std::path::Path;

use cmdr_fs::disk as fs;
use cmdr_fs::volume::NodeIdentity;
use cmdr_operation_log::store::FileLook;

use crate::mounted_dates::MountedDates;
use crate::removal::Stamp;

/// How the entry at `path` looks right before its copy reads it, a link as itself. `None` when the
/// stat fails, which the sweep reads as unprovable and keeps.
///
/// An mtime is sound HERE though the in-flight ledgers refuse one
/// (`../DETAILS.md` § "What the in-flight ledgers record"): both stats read the
/// SAME file on the SAME filesystem, so a coarse clock (FAT's two seconds)
/// truncates both alike and can't invent a change. What it can do is hide a
/// same-size save inside one tick, which is why the node rides along: an
/// editor's write-temp-then-rename gives the original a new one.
///
/// ❗ Settles the date first (`crate::mounted_dates`), or an untouched file on a mounted share would
/// get another one from the copy's own open.
pub(super) fn stamp_original(path: &Path, dates: &MountedDates) -> Option<ReadAs> {
    dates.settle(path);
    fs::symlink_metadata(path).ok().map(|metadata| ReadAs {
        stamp: Stamp::of_stat(path, &metadata),
        look: look_of(path, &metadata),
    })
}

/// How an original looked right before its copy read it.
#[derive(Debug, Clone, Copy)]
pub(super) struct ReadAs {
    /// For the sweep, within this move.
    pub(super) stamp: Stamp,
    /// For an undo, whenever that comes.
    pub(super) look: FileLook,
}

/// What the operation log's `FileLook::at` and `FileLook::at_link` say of the same entry through its
/// volume.
fn look_of(path: &Path, metadata: &fs::Metadata) -> FileLook {
    let modified = metadata.modified().ok();
    let since_1970 = modified.and_then(|date| date.duration_since(std::time::UNIX_EPOCH).ok());
    FileLook {
        size: metadata.is_file().then_some(metadata.len()),
        modified_at: since_1970.map(|date| date.as_secs()),
        identity: NodeIdentity::of_at(metadata, path),
    }
}
