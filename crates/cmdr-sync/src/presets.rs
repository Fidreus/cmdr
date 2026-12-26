//! Saved sync settings: named presets in the user's order, kept in
//! `sync-presets.json` by the host. The types live here; the list rules
//! (`save_in`, `move_in`, `rename_in`, `delete_in`) are `cmdr-presets`', which
//! Multi-rename's presets keep too. The host owns the file.
//!
//! A preset is its name, trimmed and in any case; its number is its place (new
//! goes last, edits keep it). ❌ Not a recents list.

use cmdr_fs::volume::VolumeId;
use serde::{Deserialize, Serialize};

pub use cmdr_presets::{MAX_PRESETS, PresetMove, PresetSaveRefusal, delete_in, move_in, rename_in, save_in};

use crate::model::{CompareOptions, SyncMode};

/// A folder a preset names: the volume and the path on it, as the frontend's
/// pane location spells them.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct SyncLocation {
    /// The volume's id.
    #[serde(with = "cmdr_fs::volume::stored_volume_id")]
    #[specta(type = String)]
    pub volume_id: VolumeId,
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

impl cmdr_presets::Preset for SyncPreset {
    fn id(&self) -> &str {
        &self.id
    }

    fn set_id(&mut self, id: String) {
        self.id = id;
    }

    fn name(&self) -> &str {
        &self.name
    }

    fn set_name(&mut self, name: String) {
        self.name = name;
    }
}
