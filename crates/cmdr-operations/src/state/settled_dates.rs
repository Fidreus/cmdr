//! Has a mounted share show a file's real date before the operation looks at it
//! (`../mounted_dates.rs`), and asks a local disk for a date finer than its volume's rows hold. Both
//! off the async runtime, and neither holds up a Cancel: a server that went silent answers an open
//! late or never.

use std::sync::Arc;
use std::time::SystemTime;

use cmdr_fs::app_path::AppPath;
use cmdr_fs::volume::Volume;

use super::super::mounted_dates::Settled;
use super::super::wire_paths::local_file;
use super::WriteOperationState;

impl WriteOperationState {
    /// [`MountedDates::settle`](super::super::mounted_dates::MountedDates::settle) for the file at
    /// `path` on `volume`. A server Cmdr talks to itself always says its own dates. A stop that comes
    /// first answers `Refused`.
    pub(crate) async fn settle_date(&self, volume: &dyn Volume, path: &AppPath) -> Settled {
        let Some(file) = local_file(volume, path) else {
            return Settled::AsShown;
        };
        let dates = Arc::clone(&self.mounted_dates);
        self.unless_stopped(move || dates.settle(&file))
            .await
            .unwrap_or(Settled::Refused)
    }

    /// The date of the item at `path` by its own `lstat`, a link's own for a link. `None` when
    /// `volume` isn't a local disk, when the disk didn't say, and when a stop came first.
    pub(crate) async fn date_on_disk(&self, volume: &dyn Volume, path: &AppPath) -> Option<SystemTime> {
        let file = local_file(volume, path)?;
        self.unless_stopped(move || cmdr_fs::disk::symlink_metadata(&file)?.modified())
            .await?
            .ok()
    }

    /// Runs `work` on the blocking pool. `None` once the operation stops: the thread is left to end by
    /// itself, so `work` may only look.
    pub(crate) async fn unless_stopped<T: Send + 'static>(
        &self,
        work: impl FnOnce() -> T + Send + 'static,
    ) -> Option<T> {
        let work = self.scope().host().runtime().spawn_blocking(work);
        tokio::select! {
            biased;
            done = work => done.ok(),
            () = self.stop_work.cancelled() => None,
        }
    }
}
