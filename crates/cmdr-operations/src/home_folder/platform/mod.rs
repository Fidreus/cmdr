//! Picks this OS's facts about how a folder can show up under more than one path,
//! which the home-folder guard's identity check leans on (`../../home_folder.rs`).

use std::path::{Path, PathBuf};

#[cfg_attr(target_os = "macos", path = "macos.rs")]
#[cfg_attr(target_os = "linux", path = "linux.rs")]
#[cfg_attr(any(target_os = "windows", target_family = "wasm"), path = "plain.rs")]
mod imp;

const _: fn(&Path) -> Option<PathBuf> = data_volume_twin;
const _: bool = FOLDER_HAS_ONE_PARENT;

/// The second spelling the disk gives `canonical` (the home folder's canonical path), whose
/// folders above it hold the home folder without being its ancestors by any path. `None`
/// where there's none.
pub(crate) use imp::data_volume_twin;

/// Whether a folder's identity shows under one parent only, so a parent's identity answers
/// for its children (`ParentVerdicts`). `false` where a mount can show a folder at an
/// unrelated path under the same identity.
pub(crate) use imp::FOLDER_HAS_ONE_PARENT;
