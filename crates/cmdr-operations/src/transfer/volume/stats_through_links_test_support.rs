//! [`StatsThroughLinks`]: a server whose stat follows links.

use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;

use cmdr_fs::app_path::{AppPath, AppPathBuf, PathArithmetic};
use cmdr_fs::entry::FileEntry;
use cmdr_fs::volume::{InMemoryVolume, ListingProgress, Volume, VolumeError};

/// `inner`'s files the way SFTP, SMB, and NFS answer for them: `get_metadata` follows every
/// link on the way and the one at the path itself, while `entry_kind` and a listing report a
/// link as the link. `InMemoryVolume` never follows one, so on its own it can't stand in for
/// that.
pub(crate) struct StatsThroughLinks {
    inner: Arc<InMemoryVolume>,
    /// Takes the deletes, once the links on the way are followed.
    deletes: Arc<dyn Volume>,
    /// Whether it says where a path leads. Some refuse the question.
    says_where: bool,
}

impl StatsThroughLinks {
    pub(crate) fn over(inner: &Arc<InMemoryVolume>) -> Arc<dyn Volume> {
        Self::deleting_through(inner, Arc::clone(inner) as Arc<dyn Volume>)
    }

    /// [`Self::over`] with `deletes`, a wrapper over the same `inner`, asked to delete.
    pub(crate) fn deleting_through(inner: &Arc<InMemoryVolume>, deletes: Arc<dyn Volume>) -> Arc<dyn Volume> {
        Arc::new(Self {
            inner: Arc::clone(inner),
            deletes,
            says_where: false,
        })
    }

    /// [`Self::over`] for a server that answers where a path leads.
    pub(crate) fn saying_where(inner: &Arc<InMemoryVolume>) -> Arc<dyn Volume> {
        Arc::new(Self {
            inner: Arc::clone(inner),
            deletes: Arc::clone(inner) as Arc<dyn Volume>,
            says_where: true,
        })
    }

    /// `path` with the links above its last name followed.
    fn entry(&self, path: &AppPath) -> Option<AppPathBuf> {
        let folder = self.inner.canonical_app_path(path.parent()?)?;
        folder.join(path.file_name()?).ok()
    }
}

impl Volume for StatsThroughLinks {
    cmdr_fs::plain_volume_answers!(plain =>
        delete_directory, links_land_last, listings_end_early, node_identity, reached_node,
        supports_local_fs_access, tells_links_apart, undecided_folder, unlisted_files,
        create_directory_errors_on_existing_dir, flush_writes, unknown_length_files,
    );
    fn name(&self) -> &str {
        self.inner.name()
    }

    fn root(&self) -> &AppPath {
        self.inner.root()
    }

    fn as_any(&self) -> &dyn std::any::Any {
        self
    }

    fn backend_kind(&self) -> cmdr_fs::volume::BackendKind {
        cmdr_fs::volume::BackendKind::Sftp
    }

    fn local_path(&self) -> Option<AppPathBuf> {
        None
    }

    fn list_directory<'a>(
        &'a self,
        path: &'a AppPath,
        on_progress: Option<&'a (dyn Fn(ListingProgress) + Sync)>,
    ) -> Pin<Box<dyn Future<Output = Result<Vec<FileEntry>, VolumeError>> + Send + 'a>> {
        self.inner.list_directory(path, on_progress)
    }

    fn get_metadata<'a>(
        &'a self,
        path: &'a AppPath,
    ) -> Pin<Box<dyn Future<Output = Result<FileEntry, VolumeError>> + Send + 'a>> {
        Box::pin(async move {
            let reached = self
                .inner
                .canonical_app_path(path)
                .ok_or_else(|| VolumeError::NotFound(path.as_str().to_owned()))?;
            self.inner.get_metadata(&reached).await
        })
    }

    fn entry_kind<'a>(
        &'a self,
        path: &'a AppPath,
    ) -> Pin<Box<dyn Future<Output = Result<cmdr_fs::volume::EntryKind, VolumeError>> + Send + 'a>> {
        self.inner.entry_kind(path)
    }

    fn resolved_path<'a>(
        &'a self,
        path: &'a AppPath,
    ) -> Pin<Box<dyn Future<Output = cmdr_fs::volume::RealPath> + Send + 'a>> {
        use cmdr_fs::volume::RealPath;
        Box::pin(async move {
            match (self.says_where, self.inner.canonical_app_path(path)) {
                (false, _) => RealPath::CantSay,
                (true, Some(real)) => RealPath::At(real),
                (true, None) => RealPath::NotThere,
            }
        })
    }

    fn create_directory<'a>(
        &'a self,
        path: &'a AppPath,
    ) -> Pin<Box<dyn Future<Output = Result<(), VolumeError>> + Send + 'a>> {
        self.inner.create_directory(path)
    }

    fn rename<'a>(
        &'a self,
        from: &'a AppPath,
        to: &'a AppPath,
        force: bool,
    ) -> Pin<Box<dyn Future<Output = Result<(), VolumeError>> + Send + 'a>> {
        Box::pin(async move {
            let (Some(from), Some(to)) = (self.entry(from), self.entry(to)) else {
                return Err(VolumeError::NotFound(from.as_str().to_owned()));
            };
            self.inner.rename(&from, &to, force).await
        })
    }

    fn delete<'a>(&'a self, path: &'a AppPath) -> Pin<Box<dyn Future<Output = Result<(), VolumeError>> + Send + 'a>> {
        // The links on the way are followed, one at the path itself is removed as the link.
        Box::pin(async move {
            let reached = self
                .entry(path)
                .ok_or_else(|| VolumeError::NotFound(path.as_str().to_owned()))?;
            self.deletes.delete(&reached).await
        })
    }
}
