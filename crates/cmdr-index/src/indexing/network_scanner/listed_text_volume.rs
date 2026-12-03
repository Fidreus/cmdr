//! A test backend spelled the way every remote and device backend is (#1310): its rows
//! carry the server's LITERAL text (`FileEntry.name`, and `FileEntry.path` as the backend
//! builds it), and every app path it's asked about crosses back through
//! `cmdr_fs::app_path::listed_text`, so a path that skipped the listed-text door answers
//! `NotFound`, as SMB, ADB, and MTP do.
//!
//! The inner [`InMemoryVolume`] keys a literal name the way the transition bridge spells it
//! (`AppPath::legacy_unchecked`, which escapes it), the spelling the listed-text door gives
//! too, so a path that came through the door finds its entry, and the gate here refuses the
//! one that didn't before the inner tree is asked.

use std::future::Future;
use std::pin::Pin;

use cmdr_fs::app_path::{AppPath, listed_text};
use cmdr_fs::entry::FileEntry;
use cmdr_fs::volume::{InMemoryVolume, ListingProgress, Volume, VolumeError};

type Fut<'a, T> = Pin<Box<dyn Future<Output = T> + Send + 'a>>;

/// [`InMemoryVolume`] behind the listed-text door (module docs).
pub(crate) struct ListedTextVolume {
    inner: InMemoryVolume,
}

impl ListedTextVolume {
    /// `inner`'s tree, its entries spelled with the server's literal text.
    pub(crate) fn new(inner: InMemoryVolume) -> Self {
        Self { inner }
    }

    /// `path`, or `NotFound` for a path no listed name spells (a literal escape-range code
    /// point read as a live escape), as a backend's `listed_text` crossing answers.
    fn listed(path: &AppPath) -> Result<&AppPath, VolumeError> {
        match listed_text(path.as_str()) {
            Some(_) => Ok(path),
            None => Err(VolumeError::NotFound(path.as_str().to_owned())),
        }
    }
}

impl Volume for ListedTextVolume {
    fn name(&self) -> &str {
        self.inner.name()
    }
    fn root(&self) -> &AppPath {
        self.inner.root()
    }
    fn as_any(&self) -> &dyn std::any::Any {
        self
    }
    fn list_directory<'a>(
        &'a self,
        path: &'a AppPath,
        on_progress: Option<&'a (dyn Fn(ListingProgress) + Sync)>,
    ) -> Fut<'a, Result<Vec<FileEntry>, VolumeError>> {
        Box::pin(async move { self.inner.list_directory(Self::listed(path)?, on_progress).await })
    }
    fn get_metadata<'a>(&'a self, path: &'a AppPath) -> Fut<'a, Result<FileEntry, VolumeError>> {
        Box::pin(async move { self.inner.get_metadata(Self::listed(path)?).await })
    }
    fn exists<'a>(&'a self, path: &'a AppPath) -> Fut<'a, bool> {
        Box::pin(async move {
            match Self::listed(path) {
                Ok(listed) => self.inner.exists(listed).await,
                Err(_) => false,
            }
        })
    }
    fn is_directory<'a>(&'a self, path: &'a AppPath) -> Fut<'a, Result<bool, VolumeError>> {
        Box::pin(async move { self.inner.is_directory(Self::listed(path)?).await })
    }
}
