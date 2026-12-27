//! What the drives need of the app around them, in one value.
//!
//! ❗ Everything here is asked per call, ❌ never read at launch: the index, the listings, and the
//! write engine are each built at their own point of the launch.

use std::sync::Arc;

use cmdr_fs::volume::VolumeId;
use cmdr_git::GitPortal;
use cmdr_index::Index;
use futures_util::future::BoxFuture;

use super::news::DriveNews;
use super::report::ReportError;
use crate::file_system::watcher::ListingWatches;
use crate::volumes::{LocationInfo, RowSources};

/// The app's answers.
#[cfg_attr(
    not(all(target_os = "linux", target_os = "windows")),
    allow(
        dead_code,
        reason = "the location list is Linux's, and letting watches go is Windows'"
    )
)]
pub struct FromApp {
    /// What the network is handed too: the registry with who hears of it, the volume host with the
    /// runtime, and the folder saved servers are in.
    pub network: cmdr_network::from_app::FromApp,
    /// Who hears that a volume came, left, or moved, and which ones are ejecting.
    pub news: Arc<dyn DriveNews>,
    /// The drive index.
    pub index: fn() -> &'static Index,
    /// The volumes an operation reads or writes right now. Empty when the write engine isn't up.
    pub busy_volume_ids: fn() -> Vec<VolumeId>,
    /// The device backend (MTP, ADB) that has this volume live, if one does.
    pub device_of: fn(String) -> BoxFuture<'static, Option<Arc<dyn DeviceEject>>>,
    /// What a volume list's row is built from, as of now.
    pub row_sources: fn() -> RowSources,
    /// The volume list's local rows. Blocking.
    pub list_locations: fn() -> Vec<LocationInfo>,
    /// The portal that keeps git repositories open, which an unmount has to let go of.
    pub git_portal: fn() -> Arc<GitPortal>,
    /// The change watches on the open listings, which a drive being removed has to be let go by.
    pub watches: ListingWatches,
    /// Logs an error the way the app's own `log_error!` does, so it can raise an error report.
    pub report_error: ReportError,
}

/// A device backend, as an eject needs it.
pub trait DeviceEject: Send + Sync + 'static {
    /// The backend's stable name (`"mtp"`, `"adb"`), which a refusal carries.
    fn id(&self) -> &'static str;
    /// Retires the volume. The `Err` is the backend's own diagnostic: for the log and the details
    /// line, ❌ never the message.
    fn eject<'a>(&'a self, volume_id: &'a str) -> BoxFuture<'a, Result<(), String>>;
}
