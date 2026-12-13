//! Windows and the browser: no second spelling of the home folder's ancestors, and
//! folders aren't hard linked (a junction or directory symlink is its own file to
//! `lstat`). The browser demo has no disk, so the identity check never runs there.

use std::path::{Path, PathBuf};

pub(crate) fn data_volume_twin(_canonical: &Path) -> Option<PathBuf> {
    None
}

pub(crate) const FOLDER_HAS_ONE_PARENT: bool = true;
