//! The macOS arm: the English names, which stay English on disk whatever Finder shows.

use std::path::{Path, PathBuf};

pub(crate) fn standard_home_folders(home: &Path) -> Vec<PathBuf> {
    super::ENGLISH.iter().map(|folder| home.join(folder)).collect()
}
