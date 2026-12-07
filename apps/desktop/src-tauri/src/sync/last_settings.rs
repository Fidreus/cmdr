//! The settings the dialog last had, so the next ⌥⇧F5 opens with the same knobs: the mode,
//! the compare options (the Filter's patterns included), and the show filters. Never the
//! folders: those come from the panes. One entry of its own `crate::recents` file,
//! `sync-last.json`, the shape Multi-rename's last settings use (`multi_rename/app_files.rs`).

use cmdr_recents::RecentItem;
use cmdr_sync::model::{CompareOptions, SyncMode};
use cmdr_sync::view::SyncShowFilters;
use serde::{Deserialize, Serialize};

use crate::recents::{RecentEntry, RecentsFile};

/// What the dialog last had. A field an older file lacks reads as its default.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct SyncLastSettings {
    /// Which way it syncs.
    pub mode: SyncMode,
    /// How it compares: Compare by, Subfolders, Hidden files, the Filter, and the clock options.
    #[serde(default)]
    pub options: CompareOptions,
    /// Which rows show (the → = ≠ ← and both/one-side toggles).
    #[serde(default)]
    pub filters: SyncShowFilters,
}

/// [`SyncLastSettings`] as its file's one entry.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LastSync {
    pub id: String,
    #[serde(flatten)]
    pub settings: SyncLastSettings,
}

impl LastSync {
    const ID: &'static str = "last";

    pub fn new(settings: SyncLastSettings) -> Self {
        Self {
            id: Self::ID.to_string(),
            settings,
        }
    }
}

impl RecentItem for LastSync {
    fn id(&self) -> &str {
        &self.id
    }

    fn set_id(&mut self, id: String) {
        self.id = id;
    }

    /// Always the same entry, so saving replaces it.
    fn dedupe_key(&self) -> String {
        Self::ID.to_string()
    }
}

/// The dialog's last settings. Loaded at startup; read and written through
/// `crate::commands::sync`.
pub static LAST_SETTINGS: RecentsFile<LastSync> = RecentsFile::new();

impl RecentEntry for LastSync {
    const FILENAME: &'static str = "sync-last.json";
    const LOG_TARGET: &'static str = "sync::presets";
    const LOG_NAME: &'static str = "sync last settings";
    const STATE_FILE: crate::state_recovery::StateFile = crate::state_recovery::StateFile::SyncLastSettings;
}
