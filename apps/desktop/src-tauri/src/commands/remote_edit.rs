//! Editing servers' files in the person's own apps (#2577). Pass-throughs to
//! `crate::remote_edit::RemoteEditing`.

use std::sync::Arc;

use tauri::AppHandle;

use crate::remote_edit::RemoteEditing;
use crate::remote_edit::wire::{
    PutBackCheck, PutBackOutcome, PutBackRefusal, PutBackTarget, RemoteEditActionError, RemoteEditComparison,
    RemoteEditConflictAnswer, RemoteEditStop, RemoteEdits,
};

/// The app's editing sessions. A call from before `setup()` made them finds none.
pub(super) fn editing(app: &AppHandle) -> Arc<RemoteEditing> {
    RemoteEditing::of(app).unwrap_or_else(|| Arc::new(RemoteEditing::off(crate::volume_registry::get_volume_manager())))
}

/// The files being edited, and what an earlier run left. `remote-edits-changed` carries every change after.
#[tauri::command]
#[specta::specta]
pub async fn list_remote_edits(app: AppHandle) -> RemoteEdits {
    editing(&app).list().await
}

/// Uploads a file's newest save now, whatever its automatic upload says. Also "try again" after a
/// refusal, and "upload" for an edit kept from the last run.
#[tauri::command]
#[specta::specta]
pub async fn upload_remote_edit_now(app: AppHandle, session_id: String) -> Result<(), RemoteEditActionError> {
    editing(&app).upload_now(&session_id).await
}

/// Uploads this file's saves by themselves, or not, whatever the setting says.
#[tauri::command]
#[specta::specta]
pub async fn set_remote_edit_auto_upload(
    app: AppHandle,
    session_id: String,
    enabled: bool,
) -> Result<(), RemoteEditActionError> {
    editing(&app).set_auto_upload(&session_id, enabled).await
}

/// Answers a conflict. `conflict` is the status's own: an answer to one that's over does nothing.
#[tauri::command]
#[specta::specta]
pub async fn resolve_remote_edit_conflict(
    app: AppHandle,
    session_id: String,
    conflict: u64,
    answer: RemoteEditConflictAnswer,
) -> Result<(), RemoteEditActionError> {
    editing(&app).resolve_conflict(&session_id, conflict, answer).await
}

/// The person says that what answers at the server's address is their server. `place` is the status's own:
/// a yes to something they weren't shown does nothing. The upload then goes on, conflict check included.
#[tauri::command]
#[specta::specta]
pub async fn accept_remote_edit_place(
    app: AppHandle,
    session_id: String,
    place: u64,
) -> Result<(), RemoteEditActionError> {
    editing(&app).accept_place(&session_id, place).await
}

/// For a file that's gone from the server: uploads the edit as `name (my edit).ext` in the folder it
/// was in, and goes on editing that one.
#[tauri::command]
#[specta::specta]
pub async fn save_remote_edit_as_copy(app: AppHandle, session_id: String) -> Result<(), RemoteEditActionError> {
    editing(&app).save_as_copy(&session_id).await
}

/// The person's version and the server's, for the compare window.
#[tauri::command]
#[specta::specta]
pub async fn compare_remote_edit(
    app: AppHandle,
    session_id: String,
) -> Result<RemoteEditComparison, RemoteEditActionError> {
    editing(&app).comparison(&session_id).await
}

/// Looks at what putting an original back would meet, changing nothing. Asks the server.
#[tauri::command]
#[specta::specta]
pub async fn prepare_put_back(app: AppHandle, target: PutBackTarget) -> Result<PutBackCheck, PutBackRefusal> {
    Box::pin(editing(&app).prepare_put_back(target)).await
}

/// Puts the original back, over exactly what [`prepare_put_back`] showed. For an entry of the
/// operation log it answers once that's done.
#[tauri::command]
#[specta::specta]
pub async fn confirm_put_back(app: AppHandle, check_id: String) -> Result<PutBackOutcome, PutBackRefusal> {
    let events = crate::operations_host::event_sink().map_err(|_| PutBackRefusal::Refused)?;
    Box::pin(editing(&app).confirm_put_back(&check_id, events)).await
}

/// Stops editing a file, or cancels one that's still downloading.
#[tauri::command]
#[specta::specta]
pub async fn stop_remote_edit(
    app: AppHandle,
    session_id: String,
    how: RemoteEditStop,
) -> Result<(), RemoteEditActionError> {
    editing(&app).stop(&session_id, how).await
}

/// Shows an earlier run's leftover in the OS's file manager.
#[tauri::command]
#[specta::specta]
pub async fn show_remote_edit_orphan(app: AppHandle, orphan_id: String) -> Result<(), RemoteEditActionError> {
    let file = editing(&app)
        .orphan_file(&orphan_id)
        .ok_or(RemoteEditActionError::SessionOver)?;
    let path = crate::app_text::of_native(&file).ok_or(RemoteEditActionError::FilesStayed)?;
    super::file_actions::reveal_in_file_manager(path)
        .await
        .map_err(|_| RemoteEditActionError::FilesStayed)
}

/// Moves an earlier run's leftover to the Trash.
#[tauri::command]
#[specta::specta]
pub async fn trash_remote_edit_orphan(app: AppHandle, orphan_id: String) -> Result<(), RemoteEditActionError> {
    editing(&app).trash_orphan(&orphan_id).await
}
