//! "Open with"'s remembered "Send to" apps, for Settings: pass-throughs to
//! `file_system::send_to::host`, which owns the list rules, the file, and the lookups. A change
//! answers the list after and broadcasts `send-to-changed`. Registered on every OS; only macOS's
//! menu ever remembers an app, and `openWithRules` hides the Settings card elsewhere.

use tauri::AppHandle;

use crate::file_system::send_to::list::remove;
use crate::file_system::send_to::{SendToRefusal, SendToView, host};

/// Every remembered app, most recently used first, with where each is now.
#[tauri::command]
#[specta::specta]
pub async fn send_to_list() -> Vec<SendToView> {
    host::list().await
}

/// Forgets the app at `index`. Answers the list after.
#[tauri::command]
#[specta::specta]
pub async fn send_to_remove(app: AppHandle, index: u32) -> Result<Vec<SendToView>, SendToRefusal> {
    host::change(&app, "a remove", |apps| remove(apps, index)).await
}
