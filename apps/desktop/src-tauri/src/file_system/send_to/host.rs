//! What the app asks of "Send to": the views Settings shows, a change and its `send-to-changed`
//! broadcast (Settings' removal, a menu pick through `list::note_used`), and the apps the "Open
//! with" menu draws. Portable:
//! finding an app and its icon is the open rules' seam (`open_rules/platform/`).

use std::path::PathBuf;
use std::time::Duration;

use tauri::{AppHandle, Runtime};
use tauri_specta::Event as _;

use super::super::open_rules::platform;
use super::{SEND_TO, SendToChanged, SendToEntry, SendToRefusal, SendToView};

const LOG_TARGET: &str = "send_to";

/// How long Settings waits for the apps to be found and their icons read: the open rules' wait,
/// for the same lookups. Past it, every app reads as not found (one saved on a stalled mount is
/// the lookup that hangs, and it couldn't launch either).
const VIEWS_TIMEOUT: Duration = Duration::from_secs(5);

/// The list as Settings shows it: each app found and drawn. Blocking.
fn views(entries: Vec<SendToEntry>) -> Vec<SendToView> {
    entries
        .into_iter()
        .map(|entry| {
            let resolved_path = platform::find_app(&entry.app);
            SendToView {
                icon: resolved_path.as_deref().and_then(platform::app_icon),
                resolved_path,
                app: entry.app,
            }
        })
        .collect()
}

/// [`views`] under [`VIEWS_TIMEOUT`].
async fn views_within(entries: Vec<SendToEntry>) -> Vec<SendToView> {
    let fallback = entries
        .iter()
        .map(|entry| SendToView {
            app: entry.app.clone(),
            resolved_path: None,
            icon: None,
        })
        .collect();
    let answer = cmdr_fs::deadline::blocking_with_timeout_flag(VIEWS_TIMEOUT, fallback, move || views(entries)).await;
    if answer.timed_out {
        log::warn!(target: LOG_TARGET, "Finding the Send to apps took over {VIEWS_TIMEOUT:?}, so none show as found");
    }
    answer.data
}

/// Every entry, most recently used first, with where each app is now.
pub async fn list() -> Vec<SendToView> {
    // The first use reads the file: off the async workers, like the views.
    let entries = tauri::async_runtime::spawn_blocking(|| SEND_TO.entries())
        .await
        .unwrap_or_else(|e| {
            log::warn!(target: LOG_TARGET, "Reading the Send to apps stopped: {e}");
            Vec::new()
        });
    views_within(entries).await
}

/// Changes the list as one step (with `list.rs`' functions), saves it, and when it changed, tells
/// every window (`send-to-changed`). Answers the list after.
pub async fn change<R: Runtime>(
    app: &AppHandle<R>,
    op: &str,
    change: impl FnOnce(&mut Vec<SendToEntry>) -> Result<(), SendToRefusal>,
) -> Result<Vec<SendToView>, SendToRefusal> {
    // A small local file, written under the store's lock: no wait worth a deadline.
    let edited = SEND_TO.edit(op, change)?;
    let views = views_within(edited.apps).await;
    if edited.changed
        && let Err(e) = (SendToChanged { apps: views.clone() }).emit(app)
    {
        log::warn!(target: LOG_TARGET, "Couldn't announce the Send to apps after {op}: {e}");
    }
    Ok(views)
}

/// Where each remembered app is now, most recently used first, leaving out any app that's gone:
/// what the "Open with" menu draws. Blocking: the first call reads the file, and each app is a
/// LaunchServices lookup (or a `stat` of a saved path), so call it off the main thread.
pub fn menu_apps() -> Vec<PathBuf> {
    SEND_TO
        .entries()
        .iter()
        .filter_map(|entry| platform::find_app(&entry.app))
        .collect()
}
