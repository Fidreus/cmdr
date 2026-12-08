//! Windows: a toast under Cmdr's own AppUserModelID (`platform/windows_app_identity.rs`), built
//! through the same `notify-rust` the plugin uses. The plugin posts under the bundle identifier
//! whatever the install, which names no app inside an MSIX, so Cmdr names the ID itself.

use tauri::AppHandle;

use super::super::NotificationPermission;

pub(crate) fn show(_app: &AppHandle, title: &str, body: &str) -> Result<(), String> {
    let mut toast = notify_rust::Notification::new();
    toast.summary(title).body(body);
    if let Some(id) = crate::platform::app_identity::toast_id() {
        toast.app_id(&id);
    }
    toast.show().map(drop).map_err(|err| err.to_string())
}

/// Windows has a per-app switch too (Settings > System > Notifications); reading it is
/// `ToastNotifier.Setting`, not wired yet.
pub(crate) async fn permission() -> NotificationPermission {
    NotificationPermission::Unknown
}
