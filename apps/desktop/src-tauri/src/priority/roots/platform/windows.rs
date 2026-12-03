//! The Windows arm: the English names under the user folder.

use std::path::{Path, PathBuf};

pub(crate) fn standard_home_folders(home: &Path) -> Vec<PathBuf> {
    super::ENGLISH.iter().map(|folder| home.join(folder)).collect()
}
