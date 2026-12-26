//! What a live read asks of the host's volumes: the registered volume behind an id, and the
//! pane's own archive-aware resolve for a path that crosses into an archive. The host owns the
//! registry; the crate gates the read, bounds it, and shapes what comes back.

use cmdr_fs::volume::VolumeId;
use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;

use cmdr_fs::app_path::AppPath;
use cmdr_fs::volume::{ResolvedVolume, Volume};

/// The host's volumes, for the one bounded read a listing falls back to.
pub trait LiveListing: Send + Sync {
    /// The registered volume `volume_id` names, `None` when it left since the facts were read.
    fn volume(&self, volume_id: &VolumeId) -> Option<Arc<dyn Volume>>;

    /// The pane's archive-aware resolve of `path` on `volume_id`: the volume to list it
    /// through (an archive's own when the path crosses into one), and what the resolve couldn't
    /// confirm.
    fn resolve_for_listing<'a>(
        &'a self,
        volume_id: &'a VolumeId,
        path: &'a AppPath,
    ) -> Pin<Box<dyn Future<Output = ResolvedVolume> + Send + 'a>>;
}
