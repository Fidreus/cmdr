//! IPC for Synchronize folders (⌘S, #871). Thin: the sessions are
//! `crate::sync::session`'s, the profiles file `crate::sync::profile_store`'s, the
//! settings a review reads `crate::settings::load_sync_settings`'s.
//!
//! Long work (a walk, a re-classify, the content pass, a run's source check) runs in
//! its own task on the host's runtime; a command awaits it, and `sync_cancel` ends
//! it. Each walk listing and content read carries its own stall limit
//! (`cmdr_sync::walk`, `cmdr_sync::content`), so no command needs a total deadline.
//! The grid's commands are in-memory but grow with the rows (a filter change
//! re-reads every one), so they're `async` too: off the main thread.

use std::sync::Arc;

use cmdr_operation_log::types::Initiator;
use cmdr_operations::OperationEventSink;
use cmdr_sync::model::{CompareOptions, PlanAction, SyncMode};
use cmdr_sync::profiles::{
    MAX_PROFILES, ProfileMove, ProfileSaveRefusal, SyncLocation, SyncProfile, delete_in, move_in, rename_in, save_in,
};
use cmdr_sync::view::SyncShowFilters;

use crate::operations_host::{TauriEventSink, operations, refuse_not_installed};
use crate::settings::load_sync_settings;
use crate::sync::app::{app_sync, tauri_emit};
use crate::sync::error::SyncError;
use crate::sync::profile_store::PROFILES;
use crate::sync::session::resolve_sides;
use crate::sync::wire::{
    SyncActionChanged, SyncOpened, SyncReady, SyncReview, SyncRowsPage, SyncStartedAnswer, SyncViewChanged,
};

/// Opens a session comparing `left` and `right` and starts walking both trees.
/// Answers its id at once; `SyncWalkProgress` reports each side's totals, and
/// `sync_wait_ready` hears how the walk ended. `volumeNotFound` / `invalidPath`
/// when a side can't be resolved, `rootsOverlap` when one root is or holds the other.
#[tauri::command]
#[specta::specta]
pub async fn sync_open(
    app: tauri::AppHandle,
    left: SyncLocation,
    right: SyncLocation,
    mode: SyncMode,
    options: CompareOptions,
) -> Result<SyncOpened, SyncError> {
    let (left, right) = resolve_sides(&left, &right).await?;
    let session_id = app_sync().open(left, right, mode, options, tauri_emit(app));
    Ok(SyncOpened { session_id })
}

/// Waits for the session's running walk or pass, then answers the grid's size and
/// counts and the plan's review. Without a comparison, why: `rootUnreadable`,
/// `tooLarge`, `cancelled`.
#[tauri::command]
#[specta::specta]
pub async fn sync_wait_ready(app: tauri::AppHandle, session_id: String) -> Result<SyncReady, SyncError> {
    app_sync().wait_ready(&session_id, load_sync_settings(&app)).await
}

/// Cancels the session's running walk, content pass, or source check. Answers
/// whether one was running.
#[tauri::command]
#[specta::specta]
pub async fn sync_cancel(session_id: String) -> Result<bool, SyncError> {
    app_sync().cancel(&session_id)
}

/// Ends the session (the dialog closed), cancelling its work. Answers whether it was
/// open.
#[tauri::command]
#[specta::specta]
pub async fn sync_close(session_id: String) -> bool {
    app_sync().close(&session_id)
}

/// Visible rows `fromRow..fromRow + count` of the grid (at most 500).
#[tauri::command]
#[specta::specta]
pub async fn sync_get_rows(session_id: String, from_row: u32, count: u32) -> Result<SyncRowsPage, SyncError> {
    app_sync().rows(&session_id, from_row, count)
}

/// Opens or closes a folder row of comparison `generation`. Answers the grid's new
/// size, or `staleRows` when the rows were rebuilt since.
#[tauri::command]
#[specta::specta]
pub async fn sync_set_expanded(
    session_id: String,
    generation: u32,
    item_id: u32,
    expanded: bool,
) -> Result<SyncViewChanged, SyncError> {
    app_sync().set_expanded(&session_id, generation, item_id, expanded)
}

/// The show filters (`→ = ≠ ←`, duplicates, singles). Answers the grid's new size and
/// the counts.
#[tauri::command]
#[specta::specta]
pub async fn sync_set_filters(session_id: String, filters: SyncShowFilters) -> Result<SyncViewChanged, SyncError> {
    app_sync().set_filters(&session_id, filters)
}

/// The person's action for a row of comparison `generation`, cascading to a
/// folder's subtree. One the mode can't take switches to the least permissive
/// mode that can (`modeChanged`, a new generation). Answers the visible rows to
/// draw again, `actionRefused` with the plan's typed reason, or `staleRows` when
/// the rows were rebuilt since.
#[tauri::command]
#[specta::specta]
pub async fn sync_set_action(
    session_id: String,
    generation: u32,
    item_id: u32,
    action: PlanAction,
) -> Result<SyncActionChanged, SyncError> {
    app_sync().set_action(&session_id, generation, item_id, Some(action))
}

/// Puts a row of comparison `generation` (and its subtree) back to the plan's action.
#[tauri::command]
#[specta::specta]
pub async fn sync_reset_action(
    session_id: String,
    generation: u32,
    item_id: u32,
) -> Result<SyncActionChanged, SyncError> {
    app_sync().set_action(&session_id, generation, item_id, None)
}

/// New mode and options: re-walks when Subfolders or hidden files changed, else
/// re-classifies (or only re-plans for a mode change). Waits for it, then answers
/// as `sync_wait_ready`. `busy` while a walk or pass runs.
#[tauri::command]
#[specta::specta]
pub async fn sync_set_options(
    app: tauri::AppHandle,
    session_id: String,
    mode: SyncMode,
    options: CompareOptions,
) -> Result<SyncReady, SyncError> {
    app_sync()
        .set_options(&session_id, mode, options, load_sync_settings(&app))
        .await
}

/// Compares the content of every pair whose sizes match (Compare by content),
/// reporting `SyncContentProgress`. Cancel keeps what it settled. Answers as
/// `sync_wait_ready`.
#[tauri::command]
#[specta::specta]
pub async fn sync_compare_contents(app: tauri::AppHandle, session_id: String) -> Result<SyncReady, SyncError> {
    app_sync().compare_contents(&session_id, load_sync_settings(&app)).await
}

/// The confirmation: what a run would do in groups, the guards' refusals and
/// warnings, and how each side's deletes go, with each side's facts read now.
#[tauri::command]
#[specta::specta]
pub async fn sync_summary(app: tauri::AppHandle, session_id: String) -> Result<SyncReview, SyncError> {
    app_sync().review(&session_id, load_sync_settings(&app)).await
}

/// Runs the reviewed plan as one Sync operation (queue row, progress, pause,
/// cancel), reporting progress every `progressIntervalMs` (the transfer dialogs'
/// setting). `reviewChanged` (with the new review) when anything it depends on
/// changed since the last `sync_summary`; `guardRefused` while the guards refuse it.
/// Copies whose source changed since the comparison are left out, and counted.
#[tauri::command]
#[specta::specta]
pub async fn sync_start(
    app: tauri::AppHandle,
    session_id: String,
    initiator: Initiator,
    progress_interval_ms: u64,
) -> Result<SyncStartedAnswer, SyncError> {
    let engine = operations().map_err(|e| SyncError::CouldntStart {
        error: refuse_not_installed(e),
    })?;
    let events: Arc<dyn OperationEventSink> = Arc::new(TauriEventSink::new(app.clone()));
    app_sync()
        .start(
            &session_id,
            load_sync_settings(&app),
            engine,
            events,
            initiator,
            progress_interval_ms,
        )
        .await
}

/// The saved profiles, top to bottom.
#[tauri::command]
#[specta::specta]
pub fn get_sync_profiles() -> Vec<SyncProfile> {
    PROFILES.entries()
}

/// Saves a profile at the end of the list; one with the same name is replaced where
/// it stands. Answers the list after, or `listFull` past `MAX_PROFILES`.
#[tauri::command]
#[specta::specta]
pub fn save_sync_profile(app: tauri::AppHandle, profile: SyncProfile) -> Result<Vec<SyncProfile>, ProfileSaveRefusal> {
    let mut refused = None;
    let profiles = PROFILES.edit(&app, "a save", |profiles| {
        match save_in(profiles, profile, MAX_PROFILES) {
            Ok(()) => true,
            Err(refusal) => {
                refused = Some(refusal);
                false
            }
        }
    });
    refused.map_or(Ok(profiles), Err)
}

/// Deletes a profile by id. No-op when it isn't there. Answers the list after.
#[tauri::command]
#[specta::specta]
pub fn delete_sync_profile(app: tauri::AppHandle, id: String) -> Vec<SyncProfile> {
    PROFILES.edit(&app, "a delete", |profiles| delete_in(profiles, &id))
}

/// Renames a profile in place; another profile with that name is replaced (the
/// dialog asks first). No-op for an unknown id or an empty name. Answers the list after.
#[tauri::command]
#[specta::specta]
pub fn rename_sync_profile(app: tauri::AppHandle, id: String, name: String) -> Vec<SyncProfile> {
    PROFILES.edit(&app, "a rename", |profiles| rename_in(profiles, &id, &name))
}

/// Move up / Move down: swaps a profile with its neighbor. No-op at that end of the
/// list or for an unknown id. Answers the list after.
#[tauri::command]
#[specta::specta]
pub fn move_sync_profile(app: tauri::AppHandle, id: String, direction: ProfileMove) -> Vec<SyncProfile> {
    PROFILES.edit(&app, "a move", |profiles| move_in(profiles, &id, direction))
}
