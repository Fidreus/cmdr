//! A failed operation as the evidence that a mount is gone.

use cmdr_fs::volume::{VolumeError, VolumeId};
use cmdr_network::live_volumes::LiveVolumes;

/// Observe a failed volume operation and, when its errno PROVES the active mount
/// root is gone, hand the volume's ID to a live sibling mount.
///
/// The lazy half of "liveness outranks path shape". A volume ID can be reached
/// through several mount points and the registry keeps the canonical-looking one
/// active, which is right until that mount wedges: macOS leaves a dead
/// `/Volumes/testshare` in place and lands the reconnect at `/Volumes/testshare-1`, and
/// the shortest-path rule then picks the corpse on every launch. Nothing may
/// PROBE a mount to find out (a `statfs` on a wedged one blocks 30–120 s, see
/// `crates/cmdr-volumes/src/discovery/DETAILS.md` § "Hung mounts"), so the evidence has to arrive as a
/// failed operation. Call this wherever one is observed with its volume ID in
/// hand; it does no I/O, and an OS error that says something about the FILE rather
/// than the mount changes nothing.
pub fn note_root_failure(live: &LiveVolumes, volume_id: &VolumeId, error: &VolumeError) {
    let VolumeError::IoError {
        raw_os_error: Some(errno),
        ..
    } = error
    else {
        return;
    };
    if !error.os_class().is_some_and(cmdr_volumes::is_stale_mount) {
        return;
    }

    let registry = live.registry;
    let Some(volume) = registry.get(volume_id) else {
        return;
    };
    let failed_root = volume.root();

    if let cmdr_volumes::StaleRootOutcome::Promoted { new_root } = registry.mark_root_stale(volume_id, failed_root) {
        log::info!(
            target: "cmdr_lib::file_system::volume",
            "Volume {volume_id}'s mount at {} is gone (errno {errno}); promoted it to {}, which is still live.",
            cmdr_fs::log_private::LogPrivate::dir_path(failed_root),
            cmdr_fs::log_private::LogPrivate::dir_path(&new_root),
        );
        // The switcher and every pane still point at the old root, so tell them.
        live.news.volumes_changed();
    }
}

#[cfg(test)]
#[path = "root_failure_test.rs"]
mod tests;
