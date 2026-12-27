//! The version of a file from before it was edited, for the undo of the edit.

use std::future::Future;
use std::path::PathBuf;
use std::pin::Pin;

use cmdr_fs::volume::VolumeId;
use cmdr_fs::volume::host::same_place::PlaceLook;
use cmdr_operation_log::types::OperationId;

use crate::save_landed::SaveLanded;

/// Where the host keeps originals of edited files.
///
/// Asked once per undo of an edit, right before the file is replaced, by the id its saves were
/// journaled under ([`EditEntry::op_id`](crate::EditEntry::op_id)). A missing one is a normal state
/// (its time was up, the OS cleared its temp folder), ❌ never a fault: the undo then leaves the
/// file alone, and the entry says why from there on.
///
/// Without this seam, no edit can be undone.
pub trait KeptOriginals: Send + Sync {
    /// The LOCAL file holding what edit `op_id` started from, whole, or `None` when it isn't kept.
    /// It has to stay in place while the undo uploads it.
    fn original_of<'a>(&'a self, op_id: &'a OperationId) -> Pin<Box<dyn Future<Output = Option<PathBuf>> + Send + 'a>>;

    /// The place edit `op_id`'s file was on when it was last read or saved (`Volume::place_now`), for
    /// an undo to hold the volume to: another server can answer under its id with a file of the same
    /// size and date. `None` where nobody knows, and then the undo asks nothing about it.
    fn place_of(&self, _op_id: &OperationId) -> Option<PlaceLook> {
        None
    }

    /// An undo put edit `op_id`'s original back on `volume_id`, and `landed` is the file there now.
    /// For a session that still edits it: its next save goes over that one, under a new id
    /// ([`EditRecorded::AlreadyRolledBack`](cmdr_operation_log::writer::EditRecorded)). Called from
    /// the undo, whoever asked for it, so return at once.
    fn went_back(&self, _op_id: &OperationId, _volume_id: &VolumeId, _landed: &SaveLanded) {}
}

/// Keeps nothing.
pub(crate) struct NoKeptOriginals;

impl KeptOriginals for NoKeptOriginals {
    fn original_of<'a>(&'a self, _: &'a OperationId) -> Pin<Box<dyn Future<Output = Option<PathBuf>> + Send + 'a>> {
        Box::pin(std::future::ready(None))
    }
}
