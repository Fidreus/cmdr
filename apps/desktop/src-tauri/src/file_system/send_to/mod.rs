//! "Send to" (#772): the apps a person handed a folder or a mixed selection to through "Open
//! with", or picked with its "Other…", remembered so they head the submenu next time, for
//! folders too. At most five, most recently used first. Settings lists them and removes one.
//!
//! - `list.rs`: the pure list rules (use an app, remove one, tidy a loaded file), tested on
//!   every OS.
//! - `store.rs`: `send-to-apps.json` in the app data dir, read lazily through
//!   `crate::state_recovery`, cached, written temp+rename.
//! - `host.rs`: what the app asks: the views Settings shows, a change and its `send-to-changed`
//!   broadcast, a menu pick to remember, and the apps the menu draws. Each OS's app lookup is the
//!   open rules' seam (`open_rules/platform/`): macOS finds an app by bundle id, else its path;
//!   elsewhere nothing is ever remembered, since only macOS's menu remembers a pick.
//!
//! An app is the open rules' [`RuleApp`], and two are the same app by `rules::same_app`.
//! `file_system/DETAILS.md` § "Send to" has the decisions.

pub mod host;
pub mod list;
pub mod store;

#[cfg(test)]
mod list_test;
#[cfg(test)]
mod store_test;

use std::path::PathBuf;

use serde::{Deserialize, Serialize};

use super::open_rules::RuleApp;
pub use store::SEND_TO;

// Only macOS's "Open with" menu draws the apps and remembers a pick
// (`menu/open_with/platform/macos_send_to.rs`), so off macOS nothing else names these.
const _: fn() -> Vec<PathBuf> = host::menu_apps;
const _: fn(&mut Vec<SendToEntry>, RuleApp, u64) = list::note_used;

/// One remembered app.
#[derive(Clone, Debug, Serialize, Deserialize, specta::Type, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct SendToEntry {
    pub app: RuleApp,
    /// Unix seconds of the last time it was picked from the menu.
    pub last_used: u64,
}

/// An entry as Settings shows it.
#[derive(Clone, Debug, Serialize, Deserialize, specta::Type, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct SendToView {
    pub app: RuleApp,
    /// The app's current path, or `None` when neither its bundle id nor its saved path finds it.
    pub resolved_path: Option<PathBuf>,
    /// The app's icon as a WebP data URL, when it's found and has one.
    pub icon: Option<String>,
}

/// Why changing the list was refused. Nothing is written.
#[derive(Clone, Debug, Serialize, specta::Type, PartialEq, Eq)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum SendToRefusal {
    /// The index names no entry.
    IndexOutOfRange,
}

/// `send-to-changed`: the list changed (a menu pick, a removal in Settings), so every window
/// showing it reads this one.
#[derive(Debug, Clone, Serialize, Deserialize, specta::Type, tauri_specta::Event)]
#[serde(rename_all = "camelCase")]
pub struct SendToChanged {
    /// Every entry, most recently used first, as `send_to_list` answers it.
    pub apps: Vec<SendToView>,
}
