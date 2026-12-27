//! The hidden-links guard the delete dialog asks while it's up. The rule is the engine's
//! (`cmdr_operations`' `share_links.rs`).

use cmdr_fs::volume::{VolumeId, root_volume_id, root_volume_id_ref};
use cmdr_operations::WriteOperationError;

use crate::commands::wire_path;
use crate::operations_host::operations;

/// The refusal a delete of `sources` would meet because folders on their network share may be
/// links to other folders nobody can see, or `None` when it may go ahead. Connects to the share
/// directly first, where that's allowed and isn't up yet, so it can take as long as a sign-in
/// does: ❌ never awaited before a dialog opens. The start asks again, so a lost answer only
/// costs the early word.
#[tauri::command]
#[specta::specta]
pub async fn check_hidden_links(sources: Vec<String>, volume_id: Option<String>) -> Option<WriteOperationError> {
    let engine = operations().ok()?;
    let volume_id = volume_id.map_or_else(root_volume_id, VolumeId::from_wire);
    match wire_path::pre_check_paths(&sources, volume_id == *root_volume_id_ref()) {
        Ok(sources) => engine.hidden_links_guard(&volume_id, &sources).await,
        Err(refusal) => Some(WriteOperationError::from(refusal)),
    }
}
