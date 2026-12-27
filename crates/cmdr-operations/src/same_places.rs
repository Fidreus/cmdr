//! Whether two folders a MOVE runs between turned out to be one, reached through two volumes: a
//! share Finder mounted beside Cmdr's own connection to it, or two connections to one server.
//!
//! Only the answers live here, on the op state; `transfer/volume/same_place.rs` asks for them and
//! holds the why.

use std::collections::HashMap;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};

use cmdr_fs::app_path::{AppPath, AppPathBuf, PathArithmetic};
use cmdr_fs::ignore_poison::IgnorePoison;

/// A move's answers so far, by (source folder, destination folder).
// DEFAULT-OK: a fresh operation asked nothing yet, and only a move asks at all.
#[derive(Debug, Default)]
pub(crate) struct SamePlaces {
    removes_originals: AtomicBool,
    answers: Mutex<HashMap<(AppPathBuf, AppPathBuf), bool>>,
}

impl SamePlaces {
    /// This operation removes its originals once they're copied, so it has to know.
    pub(crate) fn ask_from_here(&self) {
        self.removes_originals.store(true, Ordering::Relaxed);
    }

    /// Whether this operation asks at all: a copy over itself keeps its bytes.
    pub(crate) fn asks(&self) -> bool {
        self.removes_originals.load(Ordering::Relaxed)
    }

    /// The answer for `source` and `dest`, when it's known: their own, or that two folders above
    /// them, down the same names, are different places, which makes these different too.
    pub(crate) fn known(&self, source: &AppPath, dest: &AppPath) -> Option<bool> {
        let answers = self.answers.lock_ignore_poison();
        let mut pair = (source.to_owned(), dest.to_owned());
        if let Some(answer) = answers.get(&pair) {
            return Some(*answer);
        }
        while pair.0.file_name() == pair.1.file_name() {
            pair = (pair.0.parent()?.to_owned(), pair.1.parent()?.to_owned());
            if answers.get(&pair) == Some(&false) {
                return Some(false);
            }
        }
        None
    }

    /// Keeps the server's answer.
    pub(crate) fn note(&self, source: &AppPath, dest: &AppPath, same: bool) {
        let pair = (source.to_owned(), dest.to_owned());
        self.answers.lock_ignore_poison().insert(pair, same);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use cmdr_fs::app_path;

    #[test]
    fn two_places_stay_two_further_down_the_same_names() {
        let places = SamePlaces::default();
        places.note(app_path!("/src"), app_path!("/dst"), false);
        assert_eq!(places.known(app_path!("/src"), app_path!("/dst")), Some(false));
        assert_eq!(places.known(app_path!("/src/a/b"), app_path!("/dst/a/b")), Some(false));
        // Another name on the way can lead back, and a folder beside it wasn't asked for.
        assert_eq!(places.known(app_path!("/src/a"), app_path!("/dst/b")), None);
        assert_eq!(places.known(app_path!("/other"), app_path!("/dst")), None);
    }

    #[test]
    fn one_place_says_nothing_about_the_folders_in_it() {
        let places = SamePlaces::default();
        places.note(app_path!("/src"), app_path!("/dst"), true);
        assert_eq!(places.known(app_path!("/src/a"), app_path!("/dst/a")), None);
    }
}
