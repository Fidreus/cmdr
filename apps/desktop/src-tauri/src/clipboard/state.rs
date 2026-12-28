//! What this process last put on the clipboard, as far as a paste has to know it.
//!
//! - **A cut of local files**: we write them as a copy and record the source paths here. On paste,
//!   we check whether the clipboard still matches the cut set to decide between copy and move.
//! - **An entry of files on a server or a phone** (`remote.rs`): its mark, so a paste can tell an
//!   entry this very process wrote from one a second Cmdr, an earlier run, or another app did.
//!
//! One value, so each write replaces the other kind, as on the clipboard itself.

use std::path::PathBuf;
use std::sync::{LazyLock, RwLock};

use super::remote::EntryMark;
use crate::ignore_poison::RwLockIgnorePoison;

enum LastWrite {
    CutFiles(Vec<PathBuf>),
    Entry(EntryMark),
}

static LAST_WRITE: LazyLock<RwLock<Option<LastWrite>>> = LazyLock::new(|| RwLock::new(None));

pub fn set_cut_state(paths: Vec<PathBuf>) {
    *LAST_WRITE.write_ignore_poison() = Some(LastWrite::CutFiles(paths));
}

/// Forgets the cut, and an entry with it.
pub fn clear_cut_state() {
    *LAST_WRITE.write_ignore_poison() = None;
}

pub fn get_cut_state() -> Option<Vec<PathBuf>> {
    match &*LAST_WRITE.read_ignore_poison() {
        Some(LastWrite::CutFiles(paths)) => Some(paths.clone()),
        _ => None,
    }
}

/// This process just wrote the entry `mark` names.
pub(crate) fn set_entry(mark: EntryMark) {
    *LAST_WRITE.write_ignore_poison() = Some(LastWrite::Entry(mark));
}

/// Whether `mark` names the last thing this process wrote.
pub(crate) fn wrote_entry(mark: &EntryMark) -> bool {
    matches!(&*LAST_WRITE.read_ignore_poison(), Some(LastWrite::Entry(last)) if last == mark)
}

/// The clipboard holds something else than the entry this process wrote, so that entry is over: the
/// same bytes turning up later are somebody's replay.
pub(crate) fn forget_entry() {
    let mut last = LAST_WRITE.write_ignore_poison();
    if matches!(&*last, Some(LastWrite::Entry(_))) {
        *last = None;
    }
}
