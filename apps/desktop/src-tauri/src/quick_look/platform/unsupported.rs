//! The answers of an OS with no Quick Look panel: nothing to preview in, and the rest are
//! no-ops. Shared by the Linux and Windows arms.

use cmdr_fs::volume::VolumeId;
use std::sync::Mutex;

use tauri::AppHandle;

use crate::quick_look::QuickLookOutcome;

/// Nothing to keep.
pub(crate) type QuickLookState = Mutex<()>;

/// Nothing to keep.
pub(crate) fn init_state() -> QuickLookState {
    Mutex::new(())
}

/// No panel opened.
pub(crate) async fn open(_app: AppHandle, _path: String, _volume_id: VolumeId) -> Result<QuickLookOutcome, String> {
    Ok(QuickLookOutcome::NotPreviewable)
}

/// No panel to re-target.
pub(crate) async fn set_path(_app: AppHandle, _path: String, _volume_id: VolumeId) -> Result<QuickLookOutcome, String> {
    Ok(QuickLookOutcome::NotPreviewable)
}

/// No panel to close.
pub(crate) async fn close(_app: AppHandle) -> Result<(), String> {
    Ok(())
}

/// Nothing is copied out to preview.
pub(crate) fn set_size_limit_mb(_mb: u64) {}

/// Nothing is copied out to preview.
pub(crate) fn apply_saved_limit(_saved_mb: Option<u64>) {}

/// No panel shows a copy.
pub(crate) fn release_shown_copy(_app: &AppHandle) {}
