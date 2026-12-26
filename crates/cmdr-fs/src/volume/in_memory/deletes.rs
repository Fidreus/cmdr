//! Removing one entry from the store.

use super::{InMemoryEntry, InMemoryVolume, shown};
use crate::app_path::AppPath;
use crate::volume::VolumeError;
use std::future::Future;
use std::pin::Pin;

impl InMemoryVolume {
    /// One file or empty folder; with `only_a_folder`, a file at the name stays and reads `NotFound`.
    pub(super) fn delete_node<'a>(
        &'a self,
        path: &'a AppPath,
        only_a_folder: bool,
    ) -> Pin<Box<dyn Future<Output = Result<(), VolumeError>> + Send + 'a>> {
        Box::pin(async move {
            let result: Result<(), VolumeError> = async {
                // A device breathes at every call (`with_yielding`; a no-op otherwise).
                self.breathe().await;
                if self.delete_fails {
                    return Err(VolumeError::IoError {
                        message: "injected delete failure".into(),
                        raw_os_error: None,
                    });
                }

                let mut entries = self.entries.write().map_err(|_| VolumeError::IoError {
                    message: "Lock poisoned".into(),
                    raw_os_error: None,
                })?;

                let normalized = self.normalize(path).into_owned();

                // `Volume::delete`'s contract is "file or EMPTY directory only"
                // (LocalPosix uses `std::fs::remove_dir`, which fails `ENOTEMPTY`;
                // SMB returns STATUS_DIRECTORY_NOT_EMPTY). Honor it here, because
                // real data-safety logic LEANS on the refusal: the same-volume
                // rename-merge preserves a skipped child's source purely by letting
                // its parent's cleanup delete fail, and the volume move's source
                // sweep relies on the same shape. A test double that deleted a
                // non-empty directory would orphan the children in the map and let
                // every such regression pass silently.
                let is_a_file = |entry: &InMemoryEntry| !entry.metadata.is_directory || entry.metadata.is_symlink;
                if only_a_folder && entries.get(&normalized).is_some_and(is_a_file) {
                    return Err(VolumeError::NotFound(shown(&normalized)));
                }
                Self::refuse_if_held(&entries, &normalized)?;

                entries
                    .remove(&normalized)
                    .ok_or_else(|| VolumeError::NotFound(shown(&normalized)))?;
                self.touch_parent_of(&mut entries, &normalized);
                Ok(())
            }
            .await;
            if result.is_ok() {
                self.patch_deleted(&self.normalize(path)).await;
            }
            result
        })
    }
}
