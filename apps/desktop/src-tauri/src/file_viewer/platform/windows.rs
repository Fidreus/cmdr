//! Windows: `GetDiskFreeSpaceExW`, already cheap.

use std::path::Path;

use cmdr_fs::volume::SpaceInfo;

/// From `GetDiskFreeSpaceExW` (`cmdr_local::space`).
pub(crate) fn drive_space(dir: &Path) -> Option<SpaceInfo> {
    cmdr_local::space::get_space_info_for_path(dir).ok()
}
