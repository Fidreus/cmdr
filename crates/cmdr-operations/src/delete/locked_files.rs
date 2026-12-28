//! Whether a file about to go wears a lock the OS would delete through.

use std::sync::Arc;

use cmdr_fs::app_path::AppPathBuf;
use cmdr_fs::volume::Volume;

use super::super::state::WriteOperationState;

/// The first of `paths` wearing a lock the OS would otherwise delete through
/// (`local_disk::locked_against_removal`), on a volume backed by the local filesystem: each asked at
/// the file the volume removes (`wire_paths::os_key_under`, anchored under the volume's root).
/// `None` straight away where no lock needs asking (macOS, Linux, a backend's paths).
pub(crate) async fn first_locked_path(
    volume: &Arc<dyn Volume>,
    state: &Arc<WriteOperationState>,
    paths: impl IntoIterator<Item = AppPathBuf>,
) -> Option<AppPathBuf> {
    if !crate::local_disk::ASKS_ABOUT_LOCKS {
        return None;
    }
    let root = volume.local_path()?;
    let paths: Vec<(AppPathBuf, std::path::PathBuf)> = paths
        .into_iter()
        .filter_map(|path| {
            let native = crate::wire_paths::os_key_under(&root, &path)?;
            Some((path, native))
        })
        .collect();
    // On the worker pool: a `stat`, which a dead share can hold for a long time.
    state
        .scope()
        .host()
        .runtime()
        .spawn_blocking(move || {
            paths
                .into_iter()
                .find_map(|(path, native)| crate::local_disk::locked_against_removal(&native).then_some(path))
        })
        .await
        .ok()
        .flatten()
}
