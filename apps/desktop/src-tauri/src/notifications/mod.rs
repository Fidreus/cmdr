//! Native system notifications: sending one, and asking the OS whether Cmdr may. Each OS's way
//! is its arm in `platform/`.

mod platform;

use serde::{Deserialize, Serialize};
use tauri::AppHandle;

/// Whether the OS will show Cmdr's notifications.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub enum NotificationPermission {
    /// The user allowed them (including macOS's quiet "provisional" delivery).
    Allowed,
    /// The user switched them off, or hasn't answered macOS's first-post prompt yet.
    Denied,
    /// Cmdr hasn't posted yet. The first post makes macOS ask.
    NotDetermined,
    /// No way to tell: not macOS, a dev build, or macOS didn't answer.
    Unknown,
}

/// Whether the OS will show Cmdr's notifications right now. Asked per send, so a user who
/// switches them back on doesn't have to restart Cmdr.
#[tauri::command]
#[specta::specta]
pub async fn get_notification_permission() -> NotificationPermission {
    platform::permission().await
}

/// Send a native notification. An `Err` carries the OS's message for the log only; nobody reads
/// it.
#[tauri::command]
#[specta::specta]
pub async fn show_notification(app: AppHandle, title: String, body: String) -> Result<(), String> {
    platform::show(&app, &title, &body)
}
