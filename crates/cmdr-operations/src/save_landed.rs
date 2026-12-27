//! What a landed save says of the file it left ([`SaveLanded`]). Apart from `save_back.rs`, so the host's
//! seam for an undo (`host/kept_originals.rs`) can name it without needing the saves themselves.

use cmdr_fs::app_path::AppPathBuf;
use cmdr_fs::volume::Unsure;
use cmdr_fs::volume::host::same_place::PlaceLook;
use cmdr_operation_log::writer::EditRecorded;

use crate::transfer::original_look::OriginalLook;

/// A landed save.
#[derive(Debug, Clone)]
pub struct SaveLanded {
    /// The file that landed, for the next save to go over.
    pub look: OriginalLook,
    /// Where it is, as the person knows it: [`SaveBack::path`](crate::SaveBack::path), or the name
    /// [`Operations::save_beside`](crate::Operations::save_beside) picked.
    pub path: AppPathBuf,
    /// The file belongs to another user or group now. A replaced file belongs to whoever is signed
    /// in. `false` too where the server doesn't say.
    pub owner_changed: bool,
    /// The file's permission bits aren't what they were: it had one no copy carries (setuid and its
    /// like), or the server refused the change.
    pub mode_changed: bool,
    /// What the file may not have kept, where the server won't say: who may open it, its tags.
    pub unsure: Unsure,
    /// What to know the place by for the next save, since a landing can change what it was known by.
    /// `None` where the volume doesn't tell.
    pub place: Option<PlaceLook>,
    /// When `place` was looked for: of several saves' looks, ❗ the latest counts, ❌ never the last to arrive.
    pub place_seen_at: crate::rt::Instant,
    /// What became of the session's journal entry; `None` when the save named none.
    pub entry: Option<EditRecorded>,
}
