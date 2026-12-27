//! What the parts that follow the open listings (the change watches, the git browser, the restic
//! views) need of the app: the listing engine, the volume host, and who hears.

use cmdr_fs::app_path::AppPath;
use cmdr_fs::volume::host::VolumeHost;
use cmdr_fs::volume::{DirectoryChange, VolumeId};
use cmdr_listing::{ListingId, Listings};

/// The app's answers. ❗ Asked per call, ❌ never kept: the listing engine is built over these very
/// parts, so it exists only after them.
pub trait ListingSide: Send + Sync + 'static {
    /// The listing engine.
    fn listings(&self) -> Listings;
    /// The volume host, and through it the runtime background work goes to.
    fn host(&self) -> VolumeHost;
    /// A directory changed on a volume: every subsystem that keeps a copy of it hears, in the order
    /// they need, then the panes.
    fn directory_changed(&self, volume_id: &VolumeId, parent: &AppPath, change: DirectoryChange);
    /// The folder `listing_id` watches is itself gone, so its pane goes to the nearest one there is.
    /// `path` is its wire text.
    fn directory_deleted(&self, listing_id: &ListingId, path: &str);
    /// A listing's watch is about to arm: where an E2E spec can hold it.
    fn before_arming(&self) {}
    /// A listing's watch is being let go for good. For a test of the order.
    fn stopped_watching(&self, _listing_id: &ListingId) {}
}
