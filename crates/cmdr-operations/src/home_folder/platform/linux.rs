//! Linux: no firmlinks, but a bind mount shows a folder (the home folder, or one
//! above it) at an unrelated path under the same identity, beneath a parent that
//! holds nothing. So every source keeps its own identity check.

use std::path::{Path, PathBuf};

pub(crate) fn data_volume_twin(_canonical: &Path) -> Option<PathBuf> {
    None
}

pub(crate) const FOLDER_HAS_ONE_PARENT: bool = false;
