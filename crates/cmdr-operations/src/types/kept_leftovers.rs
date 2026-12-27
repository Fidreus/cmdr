//! What the leftover sweep says it kept: an event that belongs to no operation.

use serde::{Deserialize, Serialize};

/// A drive or server came back carrying something an unfinished transfer left,
/// and Cmdr kept it rather than finish or remove it ([`KeptLeftover`] says
/// what, and where).
///
/// Two kinds an operation raises itself, about what it just landed
/// ([`KeptLeftover::NewerVersionKept`], [`KeptLeftover::AttributesUnsure`]).
///
/// ❗ The rest belong to NO operation, and none carries an id: the transfer that left it
/// ended in an earlier session, or before the drive was unplugged. It's the
/// leftover sweep speaking (`crates/cmdr-operations/src/in_flight_sweep.rs`), which is
/// also why the drive's name rides along rather than being looked up — by the
/// time anything could look, the operation is long gone.
///
/// Nothing is asked of the person and nothing of theirs is at risk; this exists
/// so what was kept has a findable home. Fires once per thing the sweep keeps,
/// never per launch: the record retires the moment it's settled.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct LeftoversKeptEvent {
    /// The drive's or server's display name, as the registry has it right now.
    pub volume_name: String,
    /// What was kept.
    pub kept: KeptLeftover,
}

impl LeftoversKeptEvent {
    /// The word on `name`, which landed on `volume_name` ([`KeptLeftover::AttributesUnsure`]).
    pub fn attributes_unsure(volume_name: String, name: String) -> Self {
        Self {
            volume_name,
            kept: KeptLeftover::AttributesUnsure { name },
        }
    }
}

/// What a [`LeftoversKeptEvent`] kept.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(tag = "kind", rename_all = "camelCase", rename_all_fields = "camelCase")]
pub enum KeptLeftover {
    /// A move's staging folder with files still in it, left exactly where it
    /// is: they can be the only copy, the move may already have removed the
    /// originals.
    StagingFolder {
        /// The folder's own name (`.cmdr-staging-<op>`), which is what the
        /// person would look for with hidden files shown.
        folder_name: String,
    },
    /// A landing whose temp isn't the size it was recorded at, so nothing
    /// proves it holds the file it was on its way to be: kept under a
    /// ` (recovered)` name beside where it belongs, ❌ never landed or removed.
    UnfinishedLanding {
        /// The name the file was on its way to (`notes.txt`).
        file_name: String,
        /// The name it's kept under now (`notes (recovered).txt`).
        kept_name: String,
    },
    /// A quit or a dropped drive cut off a synchronize run while a folder was
    /// replacing a file, so the file is back under its name and what had landed
    /// of the folder is beside it.
    ReplacementUndone {
        /// The file's own name, which it has again (`photos`).
        name: String,
        /// Where the part of the folder that landed is now (`photos (unfinished)`).
        kept_name: String,
    },
    /// A file or folder that was set aside to be replaced, when a quit or a dropped drive cut the
    /// operation off, and whose name something else has now: its finished replacement, or whatever
    /// took the name since. It's whole, or what the operation hadn't removed of it yet, under a
    /// ` (recovered)` name beside its own.
    OriginalKept {
        /// The name it had (`photos`).
        name: String,
        /// The name it's kept under now (`photos (recovered)`).
        kept_name: String,
    },
    /// Somebody saved a file at the very moment Cmdr replaced it with a newer one made from the
    /// version before theirs (a save of a file edited in the person's own app, a zip edit). Theirs
    /// went aside with it, so it's kept under a ` (recovered)` name beside the new one.
    ///
    /// ❗ An operation raises it itself, right as it lands. The sweep raises it too, for one a dropped
    /// drive cut off there.
    NewerVersionKept {
        /// The file's name, which the new version has (`site.conf`).
        name: String,
        /// The name their version is kept under (`site (recovered).conf`).
        kept_name: String,
    },
    /// The new version of a file landed, and what may not have been kept is who can open it, or its
    /// tags on an object store: the server wouldn't say. Somebody should look, or a private file may
    /// lie open. Raised by the operation that landed it where nothing else would say so: a change to
    /// a zip, an edit's undo, the last save of an edit that ended with it.
    AttributesUnsure {
        /// The file, or the zip that was changed (`site.zip`).
        name: String,
    },
}

/// An item a batch rename, or its undo, left under a private name has a name again: Cmdr was
/// cut off, or the drive went, while two names swapped or a name changed only its case.
///
/// ❗ Belongs to NO operation, like [`LeftoversKeptEvent`]: the leftover sweep found it
/// (`crates/cmdr-operations/src/in_flight_sweep_parked.rs`), often before any window is there
/// to hear it. Once per item: the record retires the moment the item has its name.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct RenamedItemBack {
    /// The name it had before it was hidden (`IMG_1.JPG`).
    pub name_before: String,
    /// The name it has now: that one, the one it was on its way to, or, when both were
    /// taken, a ` (recovered)` one.
    pub name_now: String,
}
