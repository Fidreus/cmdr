//! macOS: the live readout's figure, NSURL's (purgeable space counted) at `statfs` cost on most
//! calls.

use std::path::Path;

use cmdr_fs::volume::SpaceInfo;

/// Through `cmdr_local::live_space`, which re-asks NSURL only when the `statfs` reading drifts.
pub(crate) fn drive_space(dir: &Path) -> Option<SpaceInfo> {
    cmdr_local::live_space::live_volume_space(&dir.to_string_lossy())
}
