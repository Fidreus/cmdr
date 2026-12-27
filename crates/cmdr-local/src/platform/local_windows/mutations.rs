//! Creating, removing, renaming, and re-dating on a Windows disk: the bodies behind
//! `LocalWindowsVolume`'s `Volume` methods. What each promises is written on the method in
//! `local_windows.rs`.

use std::future::Future;
use std::io;
use std::path::Path;
use std::pin::Pin;
use std::sync::Arc;

use cmdr_fs::app_path::AppPath;
use cmdr_fs::dir_read::hidden_loops::refuse_acting_through;
use cmdr_fs::log_private::LogPrivate;
use cmdr_fs::metadata::{CarriedMetadata, MetadataReport};
use cmdr_fs::volume::{Answering, VolumeError};

use super::rename::rename_native_exclusive;
use super::{LocalWindowsVolume, blocking, links};

impl LocalWindowsVolume {
    pub(super) fn create_symlink_impl<'a>(
        &'a self,
        path: &'a AppPath,
        target: &'a Path,
    ) -> Pin<Box<dyn Future<Output = Result<(), VolumeError>> + Send + 'a>> {
        let at = self.located(path);
        let target = target.to_path_buf();
        let barriers = Arc::clone(&self.barriers);
        Box::pin(blocking("create_symlink", move || {
            let at = at?;
            links::create_symlink_at(&at.os, &target).map_err(|e| {
                if links::needs_link_privilege(e.raw_os_error()) {
                    VolumeError::PermissionDenied {
                        path: at.app.wire().into_owned(),
                        raw_os_error: e.raw_os_error(),
                    }
                } else if links::holds_no_links(e.raw_os_error()) {
                    VolumeError::NotSupported
                } else {
                    at.error(&e)
                }
            })?;
            // It has no bytes to sync, but the next flush answers for its entry too.
            if let Some(parent) = at.os.parent() {
                barriers.owe_dir(parent);
            }
            Ok(())
        }))
    }

    pub(super) fn create_file_impl<'a>(
        &'a self,
        path: &'a AppPath,
        content: &'a [u8],
    ) -> Pin<Box<dyn Future<Output = Result<(), VolumeError>> + Send + 'a>> {
        let at = self.located(path);
        let content = content.to_vec();
        Box::pin(blocking("create_file", move || -> Result<(), VolumeError> {
            use std::io::Write;
            let at = at?;
            // `create_new` is the no-clobber contract (`CREATE_NEW`): an existing name is
            // `AlreadyExists`, never a truncated file.
            let mut file = std::fs::OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(&at.os)
                .map_err(|e| at.error(&e))?;
            file.write_all(&content).map_err(|e| at.error(&e))
        }))
    }

    pub(super) fn create_directory_impl<'a>(
        &'a self,
        path: &'a AppPath,
    ) -> Pin<Box<dyn Future<Output = Result<(), VolumeError>> + Send + 'a>> {
        let at = self.located(path);
        Box::pin(blocking("create_dir", move || {
            let at = at?;
            std::fs::create_dir(&at.os).map_err(|e| at.error(&e))
        }))
    }

    pub(super) fn apply_metadata_impl<'a>(
        &'a self,
        path: &'a AppPath,
        carried: &'a CarriedMetadata,
        modified: Option<std::time::SystemTime>,
    ) -> Pin<Box<dyn Future<Output = MetadataReport> + Send + 'a>> {
        let at = self.locate(path);
        let carried = carried.clone();
        Box::pin(blocking("apply_metadata", move || match at {
            Ok(at) => crate::item_metadata::apply_metadata_at(&at.os, &carried, modified),
            // A path this volume can't place holds nothing it was handed.
            Err(_) => MetadataReport::none_applicable(&carried, modified),
        }))
    }

    pub(super) fn delete_impl<'a>(
        &'a self,
        path: &'a AppPath,
    ) -> Pin<Box<dyn Future<Output = Result<(), VolumeError>> + Send + 'a>> {
        let at = self.located(path);
        Box::pin(blocking("delete", move || {
            let at = at?;
            let metadata = std::fs::symlink_metadata(&at.os).map_err(|e| at.error(&e))?;
            if metadata.is_file() && metadata.permissions().readonly() {
                const ERROR_ACCESS_DENIED: i32 = 5;
                return Err(at.error(&io::Error::from_raw_os_error(ERROR_ACCESS_DENIED)));
            }
            // A folder link goes through `RemoveDirectoryW`, as the link (`remove_leaf_of`).
            links::remove_leaf_of(&at.os, &metadata).map_err(|e| {
                log::warn!(
                    target: "local_windows",
                    "delete: {} failed: {e} (kind={:?}, os error={:?})",
                    LogPrivate::path(&at.app),
                    e.kind(),
                    e.raw_os_error()
                );
                at.error(&e)
            })
        }))
    }

    pub(super) fn delete_directory_impl<'a>(&'a self, path: &'a AppPath) -> Answering<'a, Result<(), VolumeError>> {
        let at = self.located(path);
        Box::pin(blocking("delete_directory", move || {
            let at = at?;
            let metadata = std::fs::symlink_metadata(&at.os).map_err(|e| at.error(&e))?;
            if !metadata.is_dir() {
                return Err(at.error(&io::Error::from(io::ErrorKind::NotFound)));
            }
            links::remove_leaf_of(&at.os, &metadata).map_err(|e| at.error(&e))
        }))
    }

    pub(super) fn rename_impl<'a>(
        &'a self,
        from: &'a AppPath,
        to: &'a AppPath,
        force: bool,
    ) -> Pin<Box<dyn Future<Output = Result<(), VolumeError>> + Send + 'a>> {
        let ends = self.located(from).and_then(|from| Ok((from, self.located(to)?)));
        let barriers = Arc::clone(&self.barriers);
        Box::pin(blocking("rename", move || {
            let (from, to) = ends?;
            if !force && from.app != to.app {
                rename_native_exclusive(&from.os, &to.os)
            } else {
                for end in [&from, &to] {
                    refuse_acting_through(&end.os).map_err(|e| end.error(&e))?;
                }
                std::fs::rename(&from.os, &to.os)
            }
            .map_err(|e| match e.kind() {
                // `crate::rename_volume_error`'s rule: the destination is what's taken.
                io::ErrorKind::AlreadyExists | io::ErrorKind::DirectoryNotEmpty => to.error(&e),
                _ => from.error(&e),
            })?;
            // A sync failure noted under the temp's name follows it, so the flush names the
            // file the user sees.
            barriers.note_renamed(&from.os, &to.os);
            Ok(())
        }))
    }
}
