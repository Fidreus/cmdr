//! [`RealPath`]: what a volume says about where a path leads.

use crate::app_path::AppPathBuf;

/// Where a path really is, every link on the way followed (`Volume::resolved_path`).
///
/// ❗ [`Self::CantSay`] is no "it's where it says": a caller about to remove something for want of
/// an answer asks another way, or leaves it be.
#[derive(Debug, Clone, PartialEq, Eq)]
#[must_use]
pub enum RealPath {
    /// It's here.
    At(AppPathBuf),
    /// Nothing is at the path, or a link on the way leads nowhere.
    NotThere,
    /// This kind of drive has no way to say, or it couldn't be asked right now.
    CantSay,
}

impl RealPath {
    /// The place, where there is one to name.
    #[must_use]
    pub fn known(self) -> Option<AppPathBuf> {
        match self {
            Self::At(real) => Some(real),
            Self::NotThere | Self::CantSay => None,
        }
    }

    /// What the OS said when asked to resolve a path: the place as `spell` writes it, or a refusal
    /// by its kind.
    pub fn of_native(
        asked: std::io::Result<std::path::PathBuf>,
        spell: impl FnOnce(&std::path::Path) -> Option<AppPathBuf>,
    ) -> Self {
        use std::io::ErrorKind::{NotADirectory, NotFound};
        match asked {
            Ok(real) => spell(&real).map_or(Self::CantSay, Self::At),
            Err(e) if matches!(e.kind(), NotFound | NotADirectory) => Self::NotThere,
            Err(_) => Self::CantSay,
        }
    }
}
