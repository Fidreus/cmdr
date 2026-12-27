//! macOS: Finder reveals, Finder's Get Info window, and the text editor LaunchServices names.

use std::path::PathBuf;

use cmdr_fs::deadline::blocking_typed_result_with_timeout;
use tokio::time::Duration;

use crate::file_system::get_info::GetInfoError;
use crate::file_system::open_rules::{RuleOpen, RuleRole, host::rule_open_for};
use crate::file_system::text_editor::{EditorOpenReport, OpenInEditorError};

/// Get Info is one no-prompt permission read and one `spawn` of `osascript`. The
/// window, or the first-time prompt, appears after the command has answered.
const GET_INFO_TIMEOUT: Duration = Duration::from_secs(5);

/// Opening a file is one `spawn` of `open`; the wait is for the installed-app
/// lookup in front of it and the name read behind it.
const OPEN_IN_EDITOR_TIMEOUT: Duration = Duration::from_secs(5);

/// A volume's Trash is a folder a pane lists (`get_trash_dir`), so there's no view to open.
pub(crate) fn open_trash_view(
    _path: &cmdr_fs::app_path::AppPath,
) -> Result<super::TrashView, cmdr_operations::MutationError> {
    Ok(super::TrashView::NoView)
}

/// Reveals `path` in Finder. The E2E build records it instead: Finder would take the front
/// position and write a `.DS_Store` into the fixture tree.
/// Finder shows it from a thread of its own, so this answers once that thread has started.
pub(crate) async fn reveal_in_file_manager(path: String) -> Result<(), super::RevealError> {
    // A path with no native form (a scheme path, a `..`) names nothing Finder can show.
    let native = crate::commands::wire_path::native(&path).map_err(|_| super::RevealError::NoPath)?;
    let path = native.to_string_lossy().into_owned();
    #[cfg(feature = "playwright-e2e")]
    {
        crate::open_mock::record(path);
        Ok(())
    }
    #[cfg(not(feature = "playwright-e2e"))]
    {
        crate::reveal::finder_handoff::reveal_in_finder(&path).map_err(|why| {
            log::warn!(target: "reveal", "Finder wasn't asked to show the item: {why}");
            super::RevealError::NotShown
        })
    }
}

/// Finder's Get Info window, under a timeout.
pub(crate) async fn get_info(path: String) -> Result<(), GetInfoError> {
    blocking_typed_result_with_timeout(
        GET_INFO_TIMEOUT,
        || GetInfoError::TimedOut,
        |detail| {
            crate::log_error!(target: "file_actions", "get_info panicked: {detail}");
            GetInfoError::TimedOut
        },
        // A path with no native form has no Finder window to ask for: nothing launches.
        move || match crate::commands::wire_path::native(&path) {
            Ok(native) => crate::file_system::get_info::open_get_info(&native),
            Err(_) => Err(GetInfoError::NotOnThisMac),
        },
    )
    .await
}

/// The Edit app an open rule names (unless `ignore_rules`), else the chosen editor, through
/// `file_system::text_editor` (which records instead of launching in the E2E build). Finding the
/// rule's app shares the deadline: a stalled one answers `TimedOut`.
pub(crate) async fn open_in_editor(
    path: String,
    app_choice: String,
    ask_about_other_editors: bool,
    ignore_rules: bool,
) -> Result<EditorOpenReport, OpenInEditorError> {
    blocking_typed_result_with_timeout(
        OPEN_IN_EDITOR_TIMEOUT,
        || OpenInEditorError::TimedOut,
        |detail| {
            crate::log_error!(target: "file_actions", "open_in_editor panicked: {detail}");
            OpenInEditorError::TimedOut
        },
        // A path with no native form has no file an editor opens: nothing launches.
        move || match crate::commands::wire_path::native(&path) {
            Ok(native) => {
                let rule = if ignore_rules {
                    RuleOpen::NoRule
                } else {
                    rule_open_for(&path, RuleRole::Edit)
                };
                crate::file_system::text_editor::platform::open_in_editor(
                    &native,
                    rule,
                    &app_choice,
                    ask_about_other_editors,
                )
            }
            Err(_) => Err(OpenInEditorError::LaunchRefused { errno: None }),
        },
    )
    .await
}

/// "View in app" on a file only a route serves (inside an archive): the View app gets a read-only
/// copy, as from "Open with", and the main window hears how that went from the same events. The E2E
/// build records the file instead, like every other open.
pub(crate) fn launch_view_copy(
    app: &tauri::AppHandle,
    path: &str,
    app_path: PathBuf,
    listing_id: Option<&cmdr_listing::ListingId>,
) -> bool {
    #[cfg(feature = "playwright-e2e")]
    {
        let _ = (app, app_path, listing_id);
        crate::open_mock::record(path.to_string());
        true
    }
    #[cfg(not(feature = "playwright-e2e"))]
    {
        use crate::menu::open_with::{Launch, launch_on_copies};

        crate::commands::wire_path::native(path).is_ok_and(|native| {
            launch_on_copies(app, crate::listing_host::listings(), vec![native], app_path, listing_id) != Launch::Not
        })
    }
}
