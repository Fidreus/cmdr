//! Direct file-action commands invoked from the command palette, context menus,
//! and menu items: reveal in the file manager, Get Info, open in the text editor the user
//! chose (plus the editor list its Settings row shows), copy text to the clipboard,
//! and the iCloud make-available-offline / remove-download pair. Thin pass-throughs
//! that shell out or delegate to `file_system`. What differs per OS is `platform/`.

mod platform;

use cmdr_fs::volume::VolumeId;
use tauri::{AppHandle, Runtime};
use tokio::time::Duration;

use crate::file_system::default_app::OpenPathError;
use crate::file_system::get_info::GetInfoError;
use crate::file_system::google_drive::DriveItemLinks;
use crate::file_system::open_selection::OpenSelectionReport;
#[cfg(any(target_os = "macos", target_os = "windows"))]
use crate::file_system::terminal::{OpenTerminalError, OpenTerminalOutcome, TerminalAppList};
#[cfg(any(target_os = "macos", target_os = "windows"))]
use crate::file_system::text_editor::TextEditorList;
use crate::file_system::text_editor::{EditorOpenOutcome, EditorOpenReport, OpenInEditorError};
use crate::file_system::view_in_app::ViewInAppOutcome;
use crate::remote_edit::RemoteEditing;
use crate::remote_edit::wire::{OpenPathOutcome, RemoteEditNotOpened, RemoteEditOpenOutcome};
#[cfg(any(target_os = "macos", target_os = "windows"))]
use cmdr_fs::deadline::{TimedOut, blocking_typed_result_with_timeout, blocking_with_timeout_flag};

/// Listing terminals is a handful of installed-app lookups and icon reads.
/// Generous enough for a custom pick sitting on a slow mount, short enough that the
/// settings row doesn't hang on one.
#[cfg(any(target_os = "macos", target_os = "windows"))]
const TERMINAL_APPS_TIMEOUT: Duration = Duration::from_secs(2);

/// Launching is one process start; the wait is for the installed-app lookup in
/// front of it.
#[cfg(any(target_os = "macos", target_os = "windows"))]
const OPEN_TERMINAL_TIMEOUT: Duration = Duration::from_secs(5);

/// Listing text editors is one LaunchServices query (the Shell's handler list on Windows) plus a
/// name and an icon read per app. Same bound as the terminal list, for a picked app on a slow
/// mount.
#[cfg(any(target_os = "macos", target_os = "windows"))]
const TEXT_EDITORS_TIMEOUT: Duration = Duration::from_secs(2);

/// Reveals a file in the OS's file manager: Finder on macOS, File Explorer with the item selected
/// on Windows, the default file manager (its parent folder) on Linux. Answers a typed
/// [`RevealError`] the frontend words when nothing showed. Async, so the Windows arm's wait for
/// the Shell (5 s at most) never holds the IPC thread.
#[tauri::command]
#[specta::specta]
pub async fn reveal_in_file_manager(path: String) -> Result<(), RevealError> {
    platform::reveal_in_file_manager(path).await
}

pub use platform::{RevealError, TrashView};

/// Opens the trash of `path`'s drive in the OS's own file manager, where that trash is a view
/// no pane lists (Windows' Recycle Bin, in File Explorer): `NoView` elsewhere and on a drive
/// with no bin, so "Go to trash" navigates a pane (`get_trash_dir`) or says there's none. A
/// few Win32 calls, under the 2 s read tier.
#[tauri::command]
#[specta::specta]
pub async fn open_trash_view(path: String) -> Result<TrashView, cmdr_operations::MutationError> {
    use cmdr_operations::MutationError;

    // The pane's path, as the app spells it; text that's no app path has no trash to show.
    let Ok(Some(path)) = super::wire_path::app_path(&path) else {
        return Ok(TrashView::NoView);
    };
    cmdr_fs::deadline::timeout_detached_typed(
        Duration::from_secs(2),
        || MutationError::TimedOut,
        |detail| MutationError::Unexpected { detail: detail.into() },
        async move {
            tokio::task::spawn_blocking(move || platform::open_trash_view(&path))
                .await
                .unwrap_or_else(|join_err| {
                    Err(MutationError::Unexpected {
                        detail: format!("the trash view didn't open: {join_err}").into(),
                    })
                })
        },
    )
    .await
}

/// Opens the OS's Get Info window for a file, or says why it won't (`file_system::get_info`).
/// A no-op where the OS has no such window.
#[tauri::command]
#[specta::specta]
pub async fn get_info(path: String) -> Result<(), GetInfoError> {
    platform::get_info(path).await
}

/// Opens a file in the text editor `app_choice` names.
///
/// Backs the `file.edit` command (F4, in both the regular and the search-results pane)
/// and the "open the freshly created file" step of the new-file flow. `app_choice` is
/// the stored `behavior.textEditorApp` value (`system`, a bundle id, or an `.app`
/// path), passed in because the frontend owns the settings store.
///
/// Answers with a report rather than a bare success: a chosen app that's gone falls
/// back to the system default and says so, and `ask_about_other_editors` adds whether
/// macOS lists any other editor, which the one-time hint needs. The `playwright-e2e`
/// build records the file into `crate::open_mock` instead of launching (inside
/// `file_system::text_editor`), so a suite run piles up no editor windows.
///
/// macOS: unless `ignore_rules`, an open rule's Edit app for the file's extension comes
/// before `app_choice` (`opened_in_rule_app`), and when that app is gone nothing opens
/// (`ruleAppMissing`). `ignore_rules` is that toast's way to `app_choice`.
#[tauri::command]
#[specta::specta]
pub async fn open_in_editor(
    app: AppHandle,
    path: String,
    app_choice: String,
    ask_about_other_editors: bool,
    ignore_rules: bool,
    volume_id: Option<String>,
) -> Result<EditorOpenReport, OpenInEditorError> {
    let editing = super::remote_edit::editing(&app);
    open_in_editor_through(
        &editing,
        path,
        app_choice,
        ask_about_other_editors,
        ignore_rules,
        volume_id.map(VolumeId::from_wire),
    )
    .await
}

/// [`open_in_editor`], a server's file through a working copy of `editing`'s.
pub(crate) async fn open_in_editor_through(
    editing: &RemoteEditing,
    path: String,
    app_choice: String,
    ask_about_other_editors: bool,
    ignore_rules: bool,
    volume_id: Option<VolumeId>,
) -> Result<EditorOpenReport, OpenInEditorError> {
    let Some(file) = editing.confirmed_server_file(volume_id.as_ref(), &path).await else {
        return platform::open_in_editor(path, app_choice, ask_about_other_editors, ignore_rules).await;
    };
    if !ignore_rules {
        check_edit_rule(&path).await?;
    }
    editing.open(
        file,
        true,
        Box::new(move |copy| {
            Box::pin(async move {
                let opened = match crate::app_text::of_native(&copy) {
                    Some(copy) => {
                        platform::open_in_editor(copy, app_choice, ask_about_other_editors, ignore_rules).await
                    }
                    None => Err(OpenInEditorError::NoPlainPath),
                };
                match opened {
                    Ok(report) => RemoteEditOpenOutcome::OpenedInEditor { report },
                    Err(error) => RemoteEditOpenOutcome::NotOpened {
                        why: RemoteEditNotOpened::Editor { error },
                    },
                }
            })
        }),
    );
    Ok(EditorOpenReport {
        outcome: EditorOpenOutcome::WorkingCopyOnItsWay,
        opened_in_name: None,
        other_editors_installed: None,
    })
}

/// Whether an open rule's Edit app for `path` is gone, asked before a server's file is fetched for it.
async fn check_edit_rule(path: &str) -> Result<(), OpenInEditorError> {
    use crate::file_system::default_app::check_rule_app;
    use crate::file_system::open_rules::RuleRole;

    edit_rule_answer(check_rule_app(path, RuleRole::Edit).await)
}

/// What F4 says of its rule's app, in its own words.
fn edit_rule_answer(app: Result<(), OpenPathError>) -> Result<(), OpenInEditorError> {
    match app {
        Ok(()) => Ok(()),
        Err(OpenPathError::RuleAppMissing { extension, app_name }) => {
            Err(OpenInEditorError::RuleAppMissing { extension, app_name })
        }
        Err(_) => Err(OpenInEditorError::TimedOut),
    }
}

/// The text editors on this Mac, the system default, and which one `app_choice`
/// names.
///
/// The settings row calls this on mount and after every write of its setting, and a
/// "Choose an app…" pick calls it with the picked path to learn what to store
/// (`chosenId`). One LaunchServices query plus a name and an icon read per app, so
/// nothing caches it; the timeout only bounds a read on a stalled mount.
#[tauri::command]
#[specta::specta]
#[cfg(any(target_os = "macos", target_os = "windows"))]
pub async fn list_text_editors(app_choice: String) -> TimedOut<TextEditorList> {
    blocking_with_timeout_flag(TEXT_EDITORS_TIMEOUT, TextEditorList::default(), move || {
        crate::file_system::text_editor::platform::list_text_editors(&app_choice)
    })
    .await
}

/// Open a file (or folder) with the system's default application.
///
/// Backs the frontend "open" action (Enter / double-click / the context menu's Open /
/// MCP `open_under_cursor` on a file entry). `volume_id` is the volume the row lives
/// on, so a volume whose paths other apps can't open right now refuses before
/// anything launches. Waits for the opener's answer, so a refusal comes back typed
/// rather than vanishing (`file_system::default_app`). Kept in Rust rather than the
/// frontend opener plugin so the `playwright-e2e` build can record the open instead
/// of spawning TextEdit/Preview/etc. per open, which the E2E suite has no way to close.
#[tauri::command]
#[specta::specta]
pub async fn open_path(
    app: AppHandle,
    path: String,
    volume_id: Option<String>,
) -> Result<OpenPathOutcome, OpenPathError> {
    let volume_id = volume_id.map(VolumeId::from_wire);
    Box::pin(super::remote_edit::editing(&app).open_path(path, volume_id, false)).await
}

/// [`open_path`] past Cmdr's open rules: the system's default app, whatever a rule says. Backs
/// the "Open in {app}" button on the toast that says a rule's app is gone (`ruleAppMissing`).
/// Off macOS, where no rules apply, it's `open_path`.
#[tauri::command]
#[specta::specta]
pub async fn open_path_ignoring_rules(
    app: AppHandle,
    path: String,
    volume_id: Option<String>,
) -> Result<OpenPathOutcome, OpenPathError> {
    let volume_id = volume_id.map(VolumeId::from_wire);
    Box::pin(super::remote_edit::editing(&app).open_path(path, volume_id, true)).await
}

/// "View in app" (⌥F3): opens a file in the View app one of Cmdr's open rules names for its
/// extension, or answers `noViewRule` with nothing launched, and the frontend runs "Open in app"
/// instead. Off macOS, where no rules apply, it's always `noViewRule`.
///
/// `volume_id` is the volume the row lives on, as for [`open_path`], and `listing_id` the pane's
/// listing it's in. A file only a route serves (inside an archive) goes to the app as a read-only
/// copy, as "Open with" sends one: `opened` then means the copy is on its way, and the
/// `open-with-*` events say how it went.
#[tauri::command]
#[specta::specta]
pub async fn view_in_app(
    app: AppHandle,
    path: String,
    volume_id: Option<String>,
    listing_id: Option<String>,
) -> Result<ViewInAppOutcome, OpenPathError> {
    let volume_id = volume_id.map(VolumeId::from_wire);
    let listing_id = listing_id.map(cmdr_listing::ListingId::from_wire);
    let needs_copy = crate::location::path_volume::routes_over_its_parent(&path);
    crate::file_system::view_in_app::view_in_app(path, volume_id, needs_copy, move |path, app_path| {
        platform::launch_view_copy(&app, path, app_path, listing_id.as_ref())
    })
    .await
}

/// Opens several files of one pane, each app started once with its files, in the order sent.
/// Backs Enter on a selection with "Open all selected files" on. The answer names every
/// file that stayed closed, and why (`file_system::open_selection`). A server's file counts as opened
/// once its working copy is on its way: `remote-edit-open-ended` says how each one went.
#[tauri::command]
#[specta::specta]
pub async fn open_selection(app: AppHandle, paths: Vec<String>, volume_id: Option<String>) -> OpenSelectionReport {
    let volume_id = volume_id.map(VolumeId::from_wire);
    Box::pin(super::remote_edit::editing(&app).open_selection(paths, volume_id)).await
}

/// E2E: the paths `open_path` recorded (oldest first), so a spec can assert that
/// the "Open in {app}" button launched the right file. Never touches the OS.
#[tauri::command]
#[specta::specta]
#[cfg(feature = "playwright-e2e")]
pub fn e2e_opened_paths() -> Vec<String> {
    crate::open_mock::snapshot()
}

/// E2E: reset the recorded open requests between tests.
#[tauri::command]
#[specta::specta]
#[cfg(feature = "playwright-e2e")]
pub fn e2e_clear_opened_paths() {
    crate::open_mock::clear();
}

/// The terminal apps installed on this machine, plus which one `app_choice` names.
///
/// `app_choice` is the stored `behavior.openTerminalHereApp` value, passed in
/// rather than read here: the frontend owns the settings store, and Rust's own
/// loader is the startup-time read only (`settings/CLAUDE.md`).
///
/// The settings row calls this on every render. Each app costs one installed-app
/// lookup plus an icon read, so there's nothing to cache; the timeout only bounds an
/// icon read on a stalled mount.
#[tauri::command]
#[specta::specta]
#[cfg(any(target_os = "macos", target_os = "windows"))]
pub async fn list_terminal_apps(app_choice: String) -> TimedOut<TerminalAppList> {
    blocking_with_timeout_flag(TERMINAL_APPS_TIMEOUT, TerminalAppList::default(), move || {
        crate::file_system::terminal::list_terminal_apps(&app_choice)
    })
    .await
}

/// Opens `path` in the terminal app `app_choice` names.
///
/// `path` is the folder the pane resolved (the cursor's folder, or the pane's own),
/// and `volume_id` is the volume it came from: the refusal for MTP, ADB, and other
/// path-less locations keys on the volume's capabilities, never on the path string.
///
/// Answers with an outcome rather than a bare success, so the frontend can word the
/// uninstalled-app fallback and the path-less refusal without parsing anything.
#[tauri::command]
#[specta::specta]
#[cfg(any(target_os = "macos", target_os = "windows"))]
pub async fn open_terminal_here(
    path: String,
    volume_id: String,
    app_choice: String,
) -> Result<OpenTerminalOutcome, OpenTerminalError> {
    let volume_id = VolumeId::from_wire(volume_id);
    blocking_typed_result_with_timeout(
        OPEN_TERMINAL_TIMEOUT,
        || OpenTerminalError::TimedOut,
        |detail| {
            crate::log_error!(target: "file_actions", "open_terminal_here panicked: {detail}");
            OpenTerminalError::TimedOut
        },
        move || match crate::commands::wire_path::app_path(&path) {
            // The OS arm crosses the folder to the spelling its launch takes.
            Ok(Some(dir)) => crate::file_system::terminal::open_terminal_here(&volume_id, &dir, &app_choice),
            // No folder a shell can `cd` into: a `..` name, or text that's no app path.
            Ok(None) | Err(_) => Ok(OpenTerminalOutcome::NotALocalPath),
        },
    )
    .await
}

/// What to call the app `app_choice` names, for the toast that says it's gone.
///
/// `null` when Cmdr carries no name for it, so the caller words the nameless
/// variant instead of showing a bundle id. Sync and I/O-free: it's a table lookup,
/// which is the only thing left once the app itself has been uninstalled.
#[tauri::command]
#[specta::specta]
#[cfg(any(target_os = "macos", target_os = "windows"))]
pub fn terminal_app_display_name(app_choice: String) -> Option<String> {
    crate::file_system::terminal::choice_display_name(&app_choice)
}

/// The name of the app a file opens in by default, for the "Opening in …" toast that
/// Enter and double-click raise, and the missing-app toast's "Open in …" button.
///
/// Unless `ignore_rules`, an open rule with an Open app for the extension answers first: its name,
/// or `None` when that app is gone (the open then refuses with `ruleAppMissing`, whose toast
/// replaces this one). With `ignore_rules`, or with no rule, the OS's default answers, asked by
/// the file's extension only
/// (`macos_icons::default_app_path_for_extension`), so a file on a slow share answers as fast
/// as a local one. `None` when the file has no extension, nothing claims it, or the lookup
/// overran: the toast then words its nameless variant.
#[tauri::command]
#[specta::specta]
#[cfg(target_os = "macos")]
pub async fn default_app_name(path: String, ignore_rules: bool) -> Option<String> {
    crate::file_system::open_with::default_app_name(path, ignore_rules).await
}

/// Copy text to clipboard
#[tauri::command]
#[specta::specta]
pub fn copy_to_clipboard<R: Runtime>(app: AppHandle<R>, text: String) -> Result<(), String> {
    crate::clipboard::platform::write_text(&app, text)
}

/// The Google Drive web URLs for an item, or `None` when the path isn't one we can
/// identify. Backs "Open in Google Drive", "Copy Google Drive link", and "Ask Gemini".
///
/// One call, one resolution: the caller picks the URL its command needs rather than
/// asking again per action. Resolution (an xattr read, or a small JSON stub for
/// Google-native docs, or Drive's mirror databases) lives in
/// `file_system::google_drive`; this is the pass-through. Async with the usual
/// blocking hop because it touches the filesystem.
#[tauri::command]
#[specta::specta]
pub async fn google_drive_links(path: String) -> Result<Option<DriveItemLinks>, String> {
    let work = tokio::task::spawn_blocking(move || {
        // A path with no native form names no Drive item: no link, as for any other.
        let Ok(path) = crate::commands::wire_path::native(&path) else {
            return None;
        };
        let is_directory = path.is_dir();
        crate::file_system::google_drive::item_links(&path, is_directory)
    });
    match tokio::time::timeout(Duration::from_secs(30), work).await {
        Ok(joined) => joined.map_err(|e| e.to_string()),
        // A wedged File Provider can hang a `getxattr`; a missing link just means
        // the caller shows nothing, so a timeout is not worth a scary message.
        Err(_elapsed) => Ok(None),
    }
}

/// Make a cloud-managed file available offline (download it). **iCloud Drive only**:
/// this routes through the `FileManager` ubiquity APIs, which accept iCloud URLs and
/// reject everything else. Third-party providers (Dropbox, Google Drive, OneDrive,
/// Box) can't be driven this way; see `file_system/cloud_actions.rs`.
#[tauri::command]
#[specta::specta]
pub async fn cloud_make_available_offline(path: String) -> Result<(), String> {
    // 30s timeout like every other fs-touching command: a wedged File Provider
    // extension can hang the blocking call indefinitely. The download request is
    // fire-and-forget server-side, so releasing the IPC on timeout is correct.
    // A path with no native form is in no iCloud Drive, which the check below says.
    let native = crate::commands::wire_path::native(&path).unwrap_or_default();
    let work = tokio::task::spawn_blocking(move || crate::file_system::cloud_actions::request_download(&native));
    match tokio::time::timeout(Duration::from_secs(30), work).await {
        Ok(joined) => joined.map_err(|e| e.to_string())?,
        Err(_elapsed) => Err("Timed out reaching iCloud — give it another try".to_string()),
    }
}

/// Evict a cloud-managed file's local copy, leaving a placeholder. Counterpart to
/// `cloud_make_available_offline`.
#[tauri::command]
#[specta::specta]
pub async fn cloud_remove_download(path: String) -> Result<(), String> {
    // 30s timeout: same hung-File-Provider risk as `cloud_make_available_offline`.
    // Eviction is fire-and-forget server-side, so releasing the IPC on timeout is fine.
    // As above: an empty path is in no iCloud Drive.
    let native = crate::commands::wire_path::native(&path).unwrap_or_default();
    let work = tokio::task::spawn_blocking(move || crate::file_system::cloud_actions::evict_item(&native));
    match tokio::time::timeout(Duration::from_secs(30), work).await {
        Ok(joined) => joined.map_err(|e| e.to_string())?,
        Err(_elapsed) => Err("Timed out reaching iCloud — give it another try".to_string()),
    }
}
