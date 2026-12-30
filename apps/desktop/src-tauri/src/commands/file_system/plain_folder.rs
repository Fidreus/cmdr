//! Whether a folder whose name says an archive or a snapshot view is a real folder. The frontend
//! goes by names (`archive-paths.ts`, `restic/path-detection.ts`), so a pane asks when it opens one.

use crate::volume_registry::get_volume_manager;
use cmdr_fs::volume::VolumeId;

/// Whether `path` on `volume_id` is a real folder of its drive, whatever its name says: a folder
/// called `old.tar`, or a `Browse snapshots` outside a restic repo. `false` for an archive, a
/// snapshot view, and anything the drive won't say. Resolves the path as a listing entering it
/// would, plus a stat.
#[tauri::command]
#[specta::specta]
pub async fn is_plain_folder(volume_id: String, path: String) -> bool {
    let Ok(path) = crate::commands::wire_path::read_on_volume(&path) else {
        return false;
    };
    get_volume_manager()
        .is_a_plain_folder(&VolumeId::from_wire(volume_id), &path)
        .await
}
