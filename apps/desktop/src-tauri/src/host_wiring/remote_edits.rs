//! Editing servers' files in the person's own apps: hands `RemoteEditing` the registry and the write
//! engine, and that engine the originals its undo puts back.

use std::future::Future;
use std::path::{Path, PathBuf};
use std::pin::Pin;
use std::sync::Arc;

use cmdr_fs::volume::VolumeId;
use cmdr_fs::volume::host::same_place::PlaceLook;
use cmdr_operation_log::types::OperationId;
use cmdr_operations::SaveLanded;
use cmdr_operations::host::KeptOriginals;
use tauri::{AppHandle, Manager as _};

use crate::remote_edit::RemoteEditing;
use crate::volume_registry::get_volume_manager;

/// Goes on with the last run's edits. Once, in `setup()`, after the volume registry and the write
/// engine. With no data dir nothing opens through a working copy.
pub(crate) fn start(app: &AppHandle, data_dir: Option<&Path>) {
    let engine = crate::operations_host::operations().ok().cloned();
    let editing = match (data_dir, engine) {
        (Some(data_dir), Some(engine)) => RemoteEditing::start(app, data_dir, get_volume_manager(), engine),
        _ => RemoteEditing::off(get_volume_manager()),
    };
    app.manage(Arc::new(editing));
}

/// The originals, for the engine's undo of an edit. The engine is there before the sessions are, so
/// they're looked up when it has news.
pub(super) struct AppKeptOriginals {
    app: Option<AppHandle>,
}

impl AppKeptOriginals {
    pub(super) fn new(app: Option<AppHandle>) -> Self {
        Self { app }
    }

    fn editing(&self) -> Option<Arc<RemoteEditing>> {
        self.app.as_ref().and_then(RemoteEditing::of)
    }
}

impl KeptOriginals for AppKeptOriginals {
    fn original_of<'a>(&'a self, op_id: &'a OperationId) -> Pin<Box<dyn Future<Output = Option<PathBuf>> + Send + 'a>> {
        Box::pin(crate::remote_edit::kept_original(op_id))
    }

    fn place_of(&self, op_id: &OperationId) -> Option<PlaceLook> {
        self.editing()?.place_of_edit(op_id)
    }

    fn went_back(&self, op_id: &OperationId, volume_id: &VolumeId, landed: &SaveLanded) {
        if let Some(editing) = self.editing() {
            editing.original_went_back(op_id, volume_id, landed);
        }
    }
}
