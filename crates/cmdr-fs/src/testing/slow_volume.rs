//! A volume that takes its time, for the bounds that have to outlast one.

use std::pin::Pin;

use crate::app_path::AppPath;
use crate::entry::FileEntry;
use crate::volume::{InMemoryVolume, ListingProgress, Volume, VolumeError};

/// A volume that answers correctly, but only after a delay: on every metadata read
/// ([`new`](Self::new)), or on the rename alone ([`renaming_slowly`](Self::renaming_slowly)).
///
/// The slow-but-alive twin of [`WedgedVolume`](super::WedgedVolume): a busy NAS holds one `stat` or listing for
/// seconds while its session stays healthy. The fixture for a bound that has to survive that
/// without mistaking it for a dead volume. Storage and the connection state come from the wrapped
/// `InMemoryVolume`, so a test decides whether the volume carries a live session.
pub struct SlowVolume {
    inner: InMemoryVolume,
    /// What every metadata read waits before answering.
    read_delay: std::time::Duration,
    /// What a `rename` waits before landing.
    rename_delay: std::time::Duration,
    /// What a new folder or file waits before landing.
    create_delay: std::time::Duration,
}

impl SlowVolume {
    /// Every metadata read takes `delay`; a rename or a create lands at once.
    pub fn new(inner: InMemoryVolume, delay: std::time::Duration) -> Self {
        Self {
            inner,
            read_delay: delay,
            rename_delay: std::time::Duration::ZERO,
            create_delay: std::time::Duration::ZERO,
        }
    }

    /// Reads answer at once; the rename itself is the one request the server holds.
    pub fn renaming_slowly(inner: InMemoryVolume, delay: std::time::Duration) -> Self {
        Self {
            inner,
            read_delay: std::time::Duration::ZERO,
            rename_delay: delay,
            create_delay: std::time::Duration::ZERO,
        }
    }

    /// Reads answer at once; creating a folder or file is what the server holds.
    pub fn creating_slowly(inner: InMemoryVolume, delay: std::time::Duration) -> Self {
        Self {
            inner,
            read_delay: std::time::Duration::ZERO,
            rename_delay: std::time::Duration::ZERO,
            create_delay: delay,
        }
    }
}

impl Volume for SlowVolume {
    fn name(&self) -> &str {
        self.inner.name()
    }

    fn root(&self) -> &AppPath {
        self.inner.root()
    }

    fn as_any(&self) -> &dyn std::any::Any {
        self
    }

    fn listings_end_early<'a>(&'a self) -> Pin<Box<dyn Future<Output = bool> + Send + 'a>> {
        self.inner.listings_end_early()
    }

    fn unlisted_files(&self) -> usize {
        self.inner.unlisted_files()
    }

    fn check_before_copying_out<'a>(
        &'a self,
        on_progress: &'a (dyn Fn(crate::volume::SourceCheckProgress) + Sync),
    ) -> crate::volume::Answering<'a, Result<(), VolumeError>> {
        self.inner.check_before_copying_out(on_progress)
    }

    fn copies_go_unchecked(&self) -> bool {
        self.inner.copies_go_unchecked()
    }

    fn links_land_last(&self) -> bool {
        self.inner.links_land_last()
    }

    fn backend_kind(&self) -> crate::volume::BackendKind {
        self.inner.backend_kind()
    }

    fn supports_local_fs_access(&self) -> bool {
        self.inner.supports_local_fs_access()
    }

    fn create_directory_errors_on_existing_dir(&self) -> bool {
        self.inner.create_directory_errors_on_existing_dir()
    }

    crate::plain_volume_answers!(plain =>
        flush_writes, unknown_length_files, delete_directory, resolved_path, tells_links_apart, undecided_folder,
        node_identity, reached_node,
    );

    fn connection_state(&self) -> Option<crate::volume::ConnectionState> {
        self.inner.connection_state()
    }

    fn list_directory<'a>(
        &'a self,
        path: &'a AppPath,
        on_progress: Option<&'a (dyn Fn(ListingProgress) + Sync)>,
    ) -> Pin<Box<dyn Future<Output = Result<Vec<FileEntry>, VolumeError>> + Send + 'a>> {
        Box::pin(async move {
            // allowed-test-sleep: the fake latency IS the fixture
            tokio::time::sleep(self.read_delay).await;
            self.inner.list_directory(path, on_progress).await
        })
    }

    fn get_metadata<'a>(
        &'a self,
        path: &'a AppPath,
    ) -> Pin<Box<dyn Future<Output = Result<FileEntry, VolumeError>> + Send + 'a>> {
        Box::pin(async move {
            // allowed-test-sleep: the fake latency IS the fixture
            tokio::time::sleep(self.read_delay).await;
            self.inner.get_metadata(path).await
        })
    }

    fn exists<'a>(&'a self, path: &'a AppPath) -> Pin<Box<dyn Future<Output = bool> + Send + 'a>> {
        Box::pin(async move {
            // allowed-test-sleep: the fake latency IS the fixture
            tokio::time::sleep(self.read_delay).await;
            self.inner.exists(path).await
        })
    }

    fn is_directory<'a>(
        &'a self,
        path: &'a AppPath,
    ) -> Pin<Box<dyn Future<Output = Result<bool, VolumeError>> + Send + 'a>> {
        Box::pin(async move {
            // allowed-test-sleep: the fake latency IS the fixture
            tokio::time::sleep(self.read_delay).await;
            self.inner.is_directory(path).await
        })
    }

    fn rename<'a>(
        &'a self,
        from: &'a AppPath,
        to: &'a AppPath,
        force: bool,
    ) -> Pin<Box<dyn Future<Output = Result<(), VolumeError>> + Send + 'a>> {
        Box::pin(async move {
            // allowed-test-sleep: the fake latency IS the fixture
            tokio::time::sleep(self.rename_delay).await;
            self.inner.rename(from, to, force).await
        })
    }

    fn create_directory<'a>(
        &'a self,
        path: &'a AppPath,
    ) -> Pin<Box<dyn Future<Output = Result<(), VolumeError>> + Send + 'a>> {
        Box::pin(async move {
            // allowed-test-sleep: the fake latency IS the fixture
            tokio::time::sleep(self.create_delay).await;
            self.inner.create_directory(path).await
        })
    }

    fn create_file<'a>(
        &'a self,
        path: &'a AppPath,
        content: &'a [u8],
    ) -> Pin<Box<dyn Future<Output = Result<(), VolumeError>> + Send + 'a>> {
        Box::pin(async move {
            // allowed-test-sleep: the fake latency IS the fixture
            tokio::time::sleep(self.create_delay).await;
            self.inner.create_file(path, content).await
        })
    }
}
