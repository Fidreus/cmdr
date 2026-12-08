//! macOS: "Send to" in "Open with" (#772). A click on a remembered app opens the rows with it
//! like any pick; a pick from "Other…", or of a listed app when a row is a folder, goes first in
//! the list. A listed pick for files alone isn't remembered: the per-extension list offers that
//! app anyway, and the list stays for what it's for. The list itself is `file_system/send_to/`.

use std::path::PathBuf;
use std::time::{SystemTime, UNIX_EPOCH};

use tauri::AppHandle;

use super::super::launch_with;
use super::{OPEN_WITH_SEND_TO_ID_PREFIX, OpenWithTarget, PickedFrom};
use crate::file_system::open_rules::platform as rules_platform;
use crate::file_system::send_to::{host, list};

const LOG_TARGET: &str = "send_to";

/// Runs a click on a remembered app (`open-with-send-to:<index>`) on the rows the menu went up
/// over, and answers whether `id` was one. Runs on the main thread, where muda delivers it.
pub(crate) fn handle_send_to_pick(app: &AppHandle<tauri::Wry>, id: &str) -> bool {
    use crate::ignore_poison::IgnorePoison;
    use tauri::Manager as _;

    let Some(index) = id.strip_prefix(OPEN_WITH_SEND_TO_ID_PREFIX) else {
        return false;
    };
    let menu_state = app.state::<crate::menu::MenuState<tauri::Wry>>();
    let ctx = menu_state.context.lock_ignore_poison();
    let app_path = index
        .parse::<usize>()
        .ok()
        .and_then(|index| ctx.macos.send_to_apps.get(index).cloned());
    let rows = ctx.paths.clone();
    let listing_id = ctx.listing_id.clone();
    drop(ctx);
    let Some(app_path) = app_path else {
        log::warn!(target: LOG_TARGET, "Open with: no remembered app for {id}");
        return true;
    };
    if rows.is_empty() {
        log::warn!(target: LOG_TARGET, "Open with: no rows for {id}");
        return true;
    }
    launch_with(app, &rows, OpenWithTarget::app(app_path.clone()), &listing_id);
    remember(app, app_path);
    true
}

/// Remembers the app a plain "Open with" pick launched, when it should be: always for "Other…",
/// and for a listed app only when a row is a folder.
pub(crate) fn remember_pick(app: &AppHandle<tauri::Wry>, target: &OpenWithTarget, picked: PickedFrom) {
    use crate::ignore_poison::IgnorePoison;
    use tauri::Manager as _;

    let Some(app_path) = target.app_path().map(std::path::Path::to_path_buf) else {
        return;
    };
    let rows_hold_a_folder = app
        .state::<crate::menu::MenuState<tauri::Wry>>()
        .context
        .lock_ignore_poison()
        .macos
        .rows_hold_a_folder;
    if picked == PickedFrom::Other || rows_hold_a_folder {
        remember(app, app_path);
    }
}

/// Puts the app at `app_path` first in "Send to", off the main thread: reading its bundle is
/// disk, and the write tells every window (`send-to-changed`).
fn remember(app: &AppHandle<tauri::Wry>, app_path: PathBuf) {
    let app = app.clone();
    tauri::async_runtime::spawn(async move {
        let rule_app = match tauri::async_runtime::spawn_blocking(move || rules_platform::rule_app_at(&app_path)).await
        {
            Ok(rule_app) => rule_app,
            Err(e) => {
                log::warn!(target: LOG_TARGET, "Send to: couldn't read the picked app's bundle: {e}");
                return;
            }
        };
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |since| since.as_secs());
        let noted = host::change(&app, "a menu pick", move |apps| {
            list::note_used(apps, rule_app, now);
            Ok(())
        })
        .await;
        if let Err(refusal) = noted {
            log::warn!(target: LOG_TARGET, "Send to: the pick wasn't remembered: {refusal:?}");
        }
    });
}
