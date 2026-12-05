//! The destination entries ONE operation has put there itself: every file,
//! link, and folder it landed, created, or renamed in.
//!
//! An Overwrite consents to replacing what was at the destination BEFORE the
//! operation, ❌ never an item the same batch just placed. Two items of one
//! batch meet at one name when their names differ only in Unicode form (a
//! byte-exact share or phone holds `café` composed and decomposed side by side,
//! and the destination takes the second as a look-alike of the first) or when
//! one name is selected from two folders. A move had already swept the first
//! item's source by then, so replacing its landing lost it outright (#1691).
//! Both conflict resolvers ask [`PlacedEntries::holds`] (or `holds_app`) before any policy or
//! prompt, and `crate::conflict::resolution_onto_own_landing` answers.
//! `transfer/DETAILS.md` § "An item the batch itself placed".
//!
//! Two key spaces, one per engine: the local engine names a destination by its
//! `std::path`, the volume engine by its app path. An operation runs on one
//! engine, so the two never meet. A look-alike clash reaches the resolver as the
//! STORED entry's path, so an exact key finds it.

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use cmdr_fs::app_path::{AppPath, AppPathBuf, PathArithmetic};
use cmdr_fs::ignore_poison::IgnorePoison;

/// What this operation placed at its destination, for its own conflict
/// resolvers. Lives on the op state (`WriteOperationState::placed`).
// DEFAULT-OK: an empty set is the truth about a fresh operation, which has placed
// nothing yet.
#[derive(Debug, Default)]
pub(crate) struct PlacedEntries {
    paths: Mutex<HashSet<PathBuf>>,
    apps: Mutex<HashSet<AppPathBuf>>,
}

impl PlacedEntries {
    /// Records that this operation put an entry at `path` (a landed file or
    /// link, a folder it created, an item it renamed in).
    pub(crate) fn note(&self, path: &Path) {
        self.paths.lock_ignore_poison().insert(path.to_path_buf());
    }

    /// Whether the entry at `path` is this operation's own: it placed `path`
    /// itself, or a folder above it. A folder it created held nothing of the
    /// user's, so everything under it came from this operation too.
    pub(crate) fn holds(&self, path: &Path) -> bool {
        let paths = self.paths.lock_ignore_poison();
        !paths.is_empty() && path.ancestors().any(|placed| paths.contains(placed))
    }

    /// [`Self::note`] for a volume path.
    pub(crate) fn note_app(&self, path: &AppPath) {
        self.apps.lock_ignore_poison().insert(path.to_owned());
    }

    /// [`Self::holds`] for a volume path.
    pub(crate) fn holds_app(&self, path: &AppPath) -> bool {
        let apps = self.apps.lock_ignore_poison();
        !apps.is_empty() && std::iter::successors(Some(path), |path| path.parent()).any(|placed| apps.contains(placed))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn holds_what_it_placed_and_everything_under_a_placed_folder() {
        let placed = PlacedEntries::default();
        placed.note(Path::new("/inbox/album"));
        placed.note(Path::new("/inbox/a.txt"));
        assert!(placed.holds(Path::new("/inbox/a.txt")));
        assert!(placed.holds(Path::new("/inbox/album")));
        assert!(placed.holds(Path::new("/inbox/album/deep/x.txt")));
        assert!(!placed.holds(Path::new("/inbox/b.txt")), "a sibling is the user's");
        assert!(!placed.holds(Path::new("/inbox")), "a folder above is the user's");
        assert!(!placed.holds(Path::new("/inbox/albums")), "a name it only prefixes");
    }

    #[test]
    fn holds_app_paths_the_same_way() {
        fn app(text: &str) -> &AppPath {
            AppPath::from_normalized(text).expect("a canonical path")
        }
        let placed = PlacedEntries::default();
        placed.note_app(app("/inbox/album"));
        assert!(placed.holds_app(app("/inbox/album")));
        assert!(placed.holds_app(app("/inbox/album/deep/x.txt")));
        assert!(!placed.holds_app(app("/inbox/albums")));
        assert!(!placed.holds_app(app("/inbox")));
        assert!(
            !placed.holds(Path::new("/inbox/album")),
            "the two key spaces never meet"
        );
    }
}
