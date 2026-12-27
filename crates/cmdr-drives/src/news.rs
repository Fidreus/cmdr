//! What the drives tell the app about volumes coming, going, and moving, one method per kind.
//! "The volume list changed" isn't here: that's `cmdr_network`'s `VolumeNews`, which both share.

use cmdr_fs::volume::VolumeId;

/// Where the drives' news goes. Called from any thread, one with no runtime included.
pub trait DriveNews: Send + Sync {
    /// A volume mounted at `volume_path` and is registered. The `Err` says why nobody could be told,
    /// for the watcher's log.
    fn volume_mounted(&self, volume_path: &str) -> Result<(), String>;
    /// The mount at `volume_path` left. `gone_id` is set only when the volume itself is gone, so
    /// every pane on it moves; with the path alone only a pane under it does. `served` names the
    /// volume that was there either way.
    fn volume_left(&self, volume_path: &str, gone_id: Option<VolumeId>, served: Option<&VolumeId>);
    /// The mounted volume `volume_id` was renamed, so its root moved from `old_root` to `new_root`
    /// with everything in it.
    fn volume_moved(&self, volume_id: &VolumeId, old_root: &str, new_root: &str);
    /// These are the volumes with an eject running now, sorted. Called in the order it changed.
    fn ejecting_changed(&self, volume_ids: Vec<VolumeId>);
}
