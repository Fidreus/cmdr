//! IPC commands over standard F-keys while Cmdr is active. Pass-throughs to `../fkey_mode/`.

use tokio::time::Duration;

use crate::fkey_mode::UsersFunctionKeyMode;
use cmdr_fs::deadline::blocking_with_timeout;

/// The worker answers within a second; this bounds a wedged one.
const READ_TIMEOUT: Duration = Duration::from_secs(2);

/// The person's own F-key mode (what they have outside Cmdr), read fresh, for the one-time
/// prompt. `unknown` off macOS and whenever the mode can't be read, which keeps the prompt quiet.
#[tauri::command]
#[specta::specta]
pub async fn get_function_key_mode() -> UsersFunctionKeyMode {
    blocking_with_timeout(
        READ_TIMEOUT,
        UsersFunctionKeyMode::Unknown,
        crate::fkey_mode::users_mode,
    )
    .await
}

/// Applies `keyboard.standardFunctionKeys` at once. Sync on purpose: it only queues a message for
/// the F-key worker, so the main thread never waits on IOKit or the disk.
#[tauri::command]
#[specta::specta]
pub fn set_standard_function_keys(enabled: bool) {
    crate::fkey_mode::set_enabled(enabled);
}
