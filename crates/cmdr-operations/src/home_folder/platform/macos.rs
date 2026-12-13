//! macOS: `/System/Volumes/Data` is the data volume's own root, and `/Users` lives on
//! it through a firmlink. Folders aren't hard linked on APFS or HFS+, and no stock
//! mount shows a folder elsewhere under its own identity.

use std::path::{Path, PathBuf};

/// The firmlink twin: the data volume's folders above `/Users` aren't ancestors of
/// `/Users/me` by any path, yet deleting them deletes the home folder.
pub(crate) fn data_volume_twin(canonical: &Path) -> Option<PathBuf> {
    let relative = canonical.strip_prefix("/").ok()?;
    // allowed-std-join: the home folder's native path
    Some(Path::new("/System/Volumes/Data").join(relative))
}

pub(crate) const FOLDER_HAS_ONE_PARENT: bool = true;
