//! Linux: `tauri-plugin-notification` posts over the freedesktop notification service. Nothing
//! says whether the desktop shows them.

use tauri::AppHandle;
use tauri_plugin_notification::NotificationExt;

use super::super::NotificationPermission;

pub(crate) fn show(app: &AppHandle, title: &str, body: &str) -> Result<(), String> {
    app.notification()
        .builder()
        .title(title)
        .body(body)
        .show()
        .map_err(|err| err.to_string())
}

pub(crate) async fn permission() -> NotificationPermission {
    NotificationPermission::Unknown
}
