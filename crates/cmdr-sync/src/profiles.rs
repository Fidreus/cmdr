//! Saved sync settings: named profiles in the user's order (TC's "Synchronize dirs"
//! profiles), kept in `sync-profiles.json` by the host. Pure types and list ops,
//! the same pattern as `cmdr-multi-rename`'s `presets.rs`: the host owns the file,
//! this owns the rules.
//!
//! The list ops (S1), each mirroring its presets twin:
//!
//! ```text
//! pub fn save_in(profiles: &mut Vec<SyncProfile>, profile: SyncProfile, max: usize)
//!     -> Result<(), ProfileSaveRefusal>   // over the same-named one in place, else last
//! pub fn move_in(profiles: &mut [SyncProfile], id: &str, direction: ProfileMove) -> bool
//! pub fn delete_in(profiles: &mut Vec<SyncProfile>, id: &str) -> bool
//! pub fn rename_in(profiles: &mut Vec<SyncProfile>, id: &str, name: &str) -> bool
//! ```
//!
//! A profile is its name, trimmed and in any case; its number is its place (new
//! goes last, edits keep it). ❌ Not a recents list.

use serde::{Deserialize, Serialize};

use crate::model::{CompareOptions, SyncMode};

/// How many profiles the list holds; saving a new one past it is refused.
pub const MAX_PROFILES: usize = 200;

/// A folder a profile names: the volume and the path on it, as the frontend's
/// pane location spells them.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct SyncLocation {
    /// The volume's id.
    pub volume_id: String,
    /// The folder's path on that volume.
    pub path: String,
}

/// One saved profile. Each folder is optional: a profile without one keeps the
/// pane's current folder on that side.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct SyncProfile {
    /// Stable across renames and moves.
    pub id: String,
    /// What the user called it.
    pub name: String,
    /// The left folder, if the profile fixes one.
    #[serde(default)]
    pub left: Option<SyncLocation>,
    /// The right folder, if the profile fixes one.
    #[serde(default)]
    pub right: Option<SyncLocation>,
    /// Which way it syncs.
    pub mode: SyncMode,
    /// How it compares, the time offset included.
    #[serde(default)]
    pub options: CompareOptions,
}

/// Why a save didn't change the list. Typed, so the dialog words it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(tag = "type", rename_all = "camelCase", rename_all_fields = "camelCase")]
pub enum ProfileSaveRefusal {
    /// The list holds `max` profiles already, and this name is a new one.
    ListFull {
        /// The cap ([`MAX_PROFILES`]).
        max: u32,
    },
}

/// Which way Move up / Move down takes a profile in the list.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub enum ProfileMove {
    /// Toward the top.
    Up,
    /// Toward the bottom.
    Down,
}
