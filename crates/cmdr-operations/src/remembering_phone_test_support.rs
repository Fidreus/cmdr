//! A phone for the cells about a last look: it answers a listing and a stat from what it remembers of a folder,
//! as MTP does for up to five seconds, and [`Volume::fresh_metadata`] from the file itself.

use std::collections::HashMap;
use std::future::Future;
use std::pin::Pin;
use std::sync::{Arc, Mutex};

use cmdr_fs::app_path::{AppPath, AppPathBuf, PathArithmetic};
use cmdr_fs::entry::FileEntry;
use cmdr_fs::ignore_poison::IgnorePoison;
use cmdr_fs::volume::{BackendKind, InMemoryVolume, ListingProgress, Volume, VolumeError};
use tokio_util::sync::CancellationToken;

type Answering<'a, T> = Pin<Box<dyn Future<Output = Result<T, VolumeError>> + Send + 'a>>;

/// One request that reached the phone.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Asked {
    /// About one file, by its number.
    Look(AppPathBuf),
    /// For everything in a folder, which a stat asks for too.
    Listing(AppPathBuf),
    Delete(AppPathBuf),
}

pub(crate) struct RememberingPhone {
    pub(crate) inner: Arc<InMemoryVolume>,
    remembered: Mutex<HashMap<AppPathBuf, Vec<FileEntry>>>,
    asked: Mutex<Vec<Asked>>,
}

impl RememberingPhone {
    pub(crate) fn over(inner: Arc<InMemoryVolume>) -> Arc<Self> {
        Arc::new(Self {
            inner,
            remembered: Mutex::default(),
            asked: Mutex::default(),
        })
    }

    /// From now on it tells of `folder` as it is now, until something is deleted there.
    pub(crate) async fn remember(&self, folder: &AppPath) {
        let rows = self.inner.list_directory(folder, None).await.expect("lists");
        self.remembered.lock_ignore_poison().insert(folder.to_owned(), rows);
    }

    /// What it was asked for since the last time this was called.
    pub(crate) fn take_asked(&self) -> Vec<Asked> {
        std::mem::take(&mut *self.asked.lock_ignore_poison())
    }

    fn note(&self, asked: Asked) {
        self.asked.lock_ignore_poison().push(asked);
    }

    async fn rows(&self, folder: &AppPath) -> Result<Vec<FileEntry>, VolumeError> {
        if let Some(rows) = self.remembered.lock_ignore_poison().get(folder) {
            return Ok(rows.clone());
        }
        self.note(Asked::Listing(folder.to_owned()));
        self.inner.list_directory(folder, None).await
    }
}

crate::forward_volume_methods!(impl Volume for RememberingPhone, inner => every_other_method {
    fn as_any(&self) -> &dyn std::any::Any {
        self
    }
    fn backend_kind(&self) -> BackendKind {
        BackendKind::Mtp
    }
    fn stat_lists_the_parent(&self) -> bool {
        true
    }
    fn list_directory<'a>(
        &'a self,
        path: &'a AppPath,
        _on_progress: Option<&'a (dyn Fn(ListingProgress) + Sync)>,
    ) -> Answering<'a, Vec<FileEntry>> {
        Box::pin(self.rows(path))
    }
    fn list_directory_with_cancel<'a>(
        &'a self,
        path: &'a AppPath,
        _on_progress: Option<&'a (dyn Fn(ListingProgress) + Sync)>,
        _cancel: Option<&'a CancellationToken>,
    ) -> Answering<'a, Vec<FileEntry>> {
        Box::pin(self.rows(path))
    }
    fn get_metadata<'a>(&'a self, path: &'a AppPath) -> Answering<'a, FileEntry> {
        Box::pin(async move {
            let Some(folder) = path.parent() else {
                return self.inner.get_metadata(path).await;
            };
            let rows = self.rows(folder).await?;
            rows.into_iter()
                .find(|row| row.path.as_app_path() == path)
                .ok_or_else(|| VolumeError::NotFound(path.wire().into_owned()))
        })
    }
    fn fresh_metadata<'a>(&'a self, path: &'a AppPath) -> Answering<'a, FileEntry> {
        self.note(Asked::Look(path.to_owned()));
        self.inner.get_metadata(path)
    }
    fn delete<'a>(&'a self, path: &'a AppPath) -> Answering<'a, ()> {
        self.note(Asked::Delete(path.to_owned()));
        if let Some(folder) = path.parent() {
            self.remembered.lock_ignore_poison().remove(folder);
        }
        self.inner.delete(path)
    }
    fn delete_with_cancel<'a>(
        &'a self,
        path: &'a AppPath,
        _cancel: Option<&'a CancellationToken>,
    ) -> Answering<'a, ()> {
        self.delete(path)
    }
});
