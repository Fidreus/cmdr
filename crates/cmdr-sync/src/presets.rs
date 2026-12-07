//! Saved sync settings: named presets in the user's order, kept in
//! `sync-presets.json` by the host. Pure types and list ops,
//! the same pattern as `cmdr-multi-rename`'s `presets.rs`: the host owns the file,
//! this owns the rules.
//!
//! The list ops, each mirroring its multi-rename twin: [`save_in`] (over the same-named
//! one in place, else last), [`move_in`], [`rename_in`], and [`delete_in`].
//!
//! A preset is its name, trimmed and in any case; its number is its place (new
//! goes last, edits keep it). ❌ Not a recents list.

use serde::{Deserialize, Serialize};

use crate::model::{CompareOptions, SyncMode};

/// How many presets the list holds; saving a new one past it is refused.
pub const MAX_PRESETS: usize = 200;

/// A folder a preset names: the volume and the path on it, as the frontend's
/// pane location spells them.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct SyncLocation {
    /// The volume's id.
    pub volume_id: String,
    /// The folder's path on that volume.
    pub path: String,
}

/// One saved preset. Each folder is optional: a preset without one keeps the
/// pane's current folder on that side.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct SyncPreset {
    /// Stable across renames and moves.
    pub id: String,
    /// What the user called it.
    pub name: String,
    /// The left folder, if the preset fixes one.
    #[serde(default)]
    pub left: Option<SyncLocation>,
    /// The right folder, if the preset fixes one.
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
pub enum SyncPresetSaveRefusal {
    /// The list holds `max` presets already, and this name is a new one.
    ListFull {
        /// The cap ([`MAX_PRESETS`]).
        max: u32,
    },
}

/// Which way Move up / Move down takes a preset in the list.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub enum SyncPresetMove {
    /// Toward the top.
    Up,
    /// Toward the bottom.
    Down,
}

impl SyncPreset {
    /// A preset is its name, trimmed and in any case: saving under a name that's
    /// taken replaces that preset.
    fn key(&self) -> String {
        name_key(&self.name)
    }
}

fn name_key(name: &str) -> String {
    name.trim().to_lowercase()
}

/// Saves `preset` (its name trimmed): over the preset with its name, where that
/// one stands, or as a new one at the end, so no other preset's number moves. A
/// new one past `max` is refused, and the list stays as it was.
pub fn save_in(presets: &mut Vec<SyncPreset>, mut preset: SyncPreset, max: usize) -> Result<(), SyncPresetSaveRefusal> {
    preset.name = preset.name.trim().to_string();
    let key = preset.key();
    if let Some(at) = presets.iter().position(|p| p.key() == key) {
        presets[at] = preset;
        // A list that somehow grew two presets with one name heals here.
        let id = presets[at].id.clone();
        presets.retain(|p| p.id == id || p.key() != key);
        return Ok(());
    }
    if presets.len() >= max {
        return Err(SyncPresetSaveRefusal::ListFull {
            max: u32::try_from(max).unwrap_or(u32::MAX),
        });
    }
    // Keep ids unique even when the caller hands over one the list holds.
    if preset.id.is_empty() || presets.iter().any(|p| p.id == preset.id) {
        preset.id = uuid::Uuid::new_v4().to_string();
    }
    presets.push(preset);
    Ok(())
}

/// Swaps preset `id` with its neighbor above or below. Returns whether it moved:
/// `false` at that end of the list, or for an unknown id.
pub fn move_in(presets: &mut [SyncPreset], id: &str, direction: SyncPresetMove) -> bool {
    let Some(at) = presets.iter().position(|p| p.id == id) else {
        return false;
    };
    let to = match direction {
        SyncPresetMove::Up => at.checked_sub(1),
        SyncPresetMove::Down => Some(at + 1).filter(|&to| to < presets.len()),
    };
    let Some(to) = to else {
        return false;
    };
    presets.swap(at, to);
    true
}

/// Deletes preset `id`; the rest keep their order. Returns whether it was there.
pub fn delete_in(presets: &mut Vec<SyncPreset>, id: &str) -> bool {
    let before = presets.len();
    presets.retain(|p| p.id != id);
    presets.len() != before
}

/// Renames preset `id` to `name` (trimmed) where it stands in the list. Another
/// preset already called that is dropped: a preset is its name, and the dialog
/// asks before replacing one. Returns whether anything changed: `false` for an
/// unknown id, an empty name, or the same name.
pub fn rename_in(presets: &mut Vec<SyncPreset>, id: &str, name: &str) -> bool {
    let name = name.trim();
    let Some(at) = presets.iter().position(|p| p.id == id) else {
        return false;
    };
    if name.is_empty() || presets[at].name == name {
        return false;
    }
    presets[at].name = name.to_string();
    let key = presets[at].key();
    presets.retain(|p| p.id == id || p.key() != key);
    true
}
