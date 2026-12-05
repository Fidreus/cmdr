//! Saved sync settings: named profiles in the user's order (TC's "Synchronize dirs"
//! profiles), kept in `sync-profiles.json` by the host. Pure types and list ops,
//! the same pattern as `cmdr-multi-rename`'s `presets.rs`: the host owns the file,
//! this owns the rules.
//!
//! The list ops, each mirroring its presets twin: [`save_in`] (over the same-named
//! one in place, else last), [`move_in`], [`rename_in`], and [`delete_in`].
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

impl SyncProfile {
    /// A profile is its name, trimmed and in any case: saving under a name that's
    /// taken replaces that profile.
    fn key(&self) -> String {
        name_key(&self.name)
    }
}

fn name_key(name: &str) -> String {
    name.trim().to_lowercase()
}

/// Saves `profile` (its name trimmed): over the profile with its name, where that
/// one stands, or as a new one at the end, so no other profile's number moves. A
/// new one past `max` is refused, and the list stays as it was.
pub fn save_in(
    profiles: &mut Vec<SyncProfile>,
    mut profile: SyncProfile,
    max: usize,
) -> Result<(), ProfileSaveRefusal> {
    profile.name = profile.name.trim().to_string();
    let key = profile.key();
    if let Some(at) = profiles.iter().position(|p| p.key() == key) {
        profiles[at] = profile;
        // A list that somehow grew two profiles with one name heals here.
        let id = profiles[at].id.clone();
        profiles.retain(|p| p.id == id || p.key() != key);
        return Ok(());
    }
    if profiles.len() >= max {
        return Err(ProfileSaveRefusal::ListFull {
            max: u32::try_from(max).unwrap_or(u32::MAX),
        });
    }
    // Keep ids unique even when the caller hands over one the list holds.
    if profile.id.is_empty() || profiles.iter().any(|p| p.id == profile.id) {
        profile.id = uuid::Uuid::new_v4().to_string();
    }
    profiles.push(profile);
    Ok(())
}

/// Swaps profile `id` with its neighbor above or below. Returns whether it moved:
/// `false` at that end of the list, or for an unknown id.
pub fn move_in(profiles: &mut [SyncProfile], id: &str, direction: ProfileMove) -> bool {
    let Some(at) = profiles.iter().position(|p| p.id == id) else {
        return false;
    };
    let to = match direction {
        ProfileMove::Up => at.checked_sub(1),
        ProfileMove::Down => Some(at + 1).filter(|&to| to < profiles.len()),
    };
    let Some(to) = to else {
        return false;
    };
    profiles.swap(at, to);
    true
}

/// Deletes profile `id`; the rest keep their order. Returns whether it was there.
pub fn delete_in(profiles: &mut Vec<SyncProfile>, id: &str) -> bool {
    let before = profiles.len();
    profiles.retain(|p| p.id != id);
    profiles.len() != before
}

/// Renames profile `id` to `name` (trimmed) where it stands in the list. Another
/// profile already called that is dropped: a profile is its name, and the dialog
/// asks before replacing one. Returns whether anything changed: `false` for an
/// unknown id, an empty name, or the same name.
pub fn rename_in(profiles: &mut Vec<SyncProfile>, id: &str, name: &str) -> bool {
    let name = name.trim();
    let Some(at) = profiles.iter().position(|p| p.id == id) else {
        return false;
    };
    if name.is_empty() || profiles[at].name == name {
        return false;
    }
    profiles[at].name = name.to_string();
    let key = profiles[at].key();
    profiles.retain(|p| p.id == id || p.key() != key);
    true
}
