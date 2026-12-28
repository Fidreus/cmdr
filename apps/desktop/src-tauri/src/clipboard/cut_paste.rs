//! The paste-as-move of files the CLIPBOARD marks as cut (Explorer's Ctrl+X, Cmdr's own on
//! Windows, or an entry of files on a server or a phone on every OS, `remote.rs`), followed from
//! the read to the move's end so the cut ends with it.
//!
//! - **Noted** by `read_clipboard_files` when the clipboard says "cut" (`note_read`), with what to
//!   do once a move took it all: tell the source ([`platform::after_cut_paste`]) or take the entry
//!   off the clipboard ([`platform::clear_remote_entry`]).
//! - **Claimed** by the move that starts on exactly those paths (`claim_for_operation`, from
//!   `move_between_volumes`, beside the drop-folder claim).
//! - **Settled** by `host_wiring::operations::terminal_effects`: a move that completed with nothing
//!   skipped does it; a cancel, a failure, or a skip just forgets it, and the cut stays.
//!
//! Portable and pure. A cut of LOCAL files is only ever noted on Windows (macOS keeps it in
//! `state.rs`, since Finder's pasteboard has no cut mark).
//!
//! [`platform::after_cut_paste`]: super::platform::after_cut_paste
//! [`platform::clear_remote_entry`]: super::platform::clear_remote_entry

use std::borrow::Cow;
use std::collections::{HashMap, HashSet, VecDeque};
use std::sync::{LazyLock, Mutex};

use cmdr_fs::app_path::AppPathBuf;
use cmdr_operation_log::types::OperationId;

use crate::ignore_poison::IgnorePoison;

/// A cut the clipboard carried at the last read: the app paths the frontend got (and sends back to
/// start the move), and what its end owes.
#[derive(Debug)]
struct MarkedCut<T> {
    app: Vec<String>,
    owed: T,
}

/// The cut a paste may claim, and the moves that claimed one. `T` is what the end of a move that
/// took everything owes the clipboard.
#[derive(Debug)]
pub(crate) struct CutPastes<T> {
    marked: Option<MarkedCut<T>>,
    /// Operation id → what its end owes.
    claimed: HashMap<OperationId, T>,
    /// The last few operations that ended before anything claimed for them, and whether each
    /// moved everything: the claim lands after the start returns, and a one-file rename can
    /// finish first (as `drop_in/folders.rs` meets it).
    ended_unclaimed: VecDeque<(OperationId, bool)>,
}

/// How many unclaimed endings to remember: far more than can race one claim.
const ENDED_MEMORY: usize = 64;

/// What a claim found.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Claimed<T> {
    /// The move doesn't take the noted cut.
    No,
    /// It does, and it's still running: its end settles it.
    Pending,
    /// It does, and it already ended: what that owes, or `None` when it left something behind.
    AlreadyEnded(Option<T>),
}

impl<T> Default for CutPastes<T> {
    fn default() -> Self {
        Self {
            marked: None,
            claimed: HashMap::new(),
            ended_unclaimed: VecDeque::new(),
        }
    }
}

impl<T> CutPastes<T> {
    /// A clipboard read: remembers its paths when the clipboard marks them cut (`owed`), else
    /// forgets any earlier cut (the clipboard moved on).
    pub(crate) fn note_read(&mut self, app: &[String], owed: Option<T>) {
        self.marked = owed.filter(|_| !app.is_empty()).map(|owed| MarkedCut {
            app: app.to_vec(),
            owed,
        });
    }

    /// A move started on `sources`: it claims the noted cut when it moves exactly those paths
    /// (any order).
    pub(crate) fn claim(&mut self, operation_id: &OperationId, sources: &[AppPathBuf]) -> Claimed<T> {
        let Some(marked) = &self.marked else {
            return Claimed::No;
        };
        let wanted: HashSet<Cow<str>> = marked.app.iter().map(|s| Cow::Borrowed(s.as_str())).collect();
        let got: HashSet<Cow<str>> = sources.iter().map(|s| s.wire()).collect();
        if wanted != got {
            return Claimed::No;
        }
        let Some(marked) = self.marked.take() else {
            return Claimed::No;
        };
        if let Some(i) = self.ended_unclaimed.iter().position(|(id, _)| id == operation_id) {
            let moved_all = self.ended_unclaimed.remove(i).is_some_and(|(_, moved_all)| moved_all);
            return Claimed::AlreadyEnded(moved_all.then_some(marked.owed));
        }
        self.claimed.insert(operation_id.clone(), marked.owed);
        Claimed::Pending
    }

    /// The operation ended: what it owes when it moved every claimed path (`moved_all`), else
    /// `None`. Either way the claim goes; an operation nothing claimed yet is remembered
    /// for a claim still on its way.
    pub(crate) fn settle(&mut self, operation_id: &OperationId, moved_all: bool) -> Option<T> {
        let Some(owed) = self.claimed.remove(operation_id) else {
            if self.ended_unclaimed.len() == ENDED_MEMORY {
                self.ended_unclaimed.pop_front();
            }
            self.ended_unclaimed.push_back((operation_id.clone(), moved_all));
            return None;
        };
        moved_all.then_some(owed)
    }
}

/// What the end of a paste-as-move does for the clipboard. ❗ Never blocks: it runs on the
/// operation's terminal event, so the OS arms work on a thread of their own or the main one.
type Owed = Box<dyn FnOnce() + Send>;

static CUT_PASTES: LazyLock<Mutex<CutPastes<Owed>>> = LazyLock::new(|| Mutex::new(CutPastes::default()));

/// [`CutPastes::note_read`] on the process-wide ledger.
pub(crate) fn note_read(app: &[String], owed: Option<Owed>) {
    CUT_PASTES.lock_ignore_poison().note_read(app, owed);
}

/// [`CutPastes::claim`] on the process-wide ledger; a move that already ended settles here.
/// Returns whether it claimed the cut.
pub(crate) fn claim_for_operation(operation_id: &OperationId, sources: &[AppPathBuf]) -> bool {
    let claimed = CUT_PASTES.lock_ignore_poison().claim(operation_id, sources);
    match claimed {
        Claimed::No => false,
        Claimed::Pending => true,
        Claimed::AlreadyEnded(settled) => {
            if let Some(owed) = settled {
                owed();
            }
            true
        }
    }
}

/// [`CutPastes::settle`] on the process-wide ledger, then what the end owes when the move took
/// everything.
pub(crate) fn settle_for_operation(operation_id: &OperationId, moved_all: bool) {
    let settled = CUT_PASTES.lock_ignore_poison().settle(operation_id, moved_all);
    if let Some(owed) = settled {
        owed();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// POSIX-shaped app paths on every host: the ledger compares text, whatever its flavor.
    fn app(paths: &[&str]) -> Vec<AppPathBuf> {
        paths
            .iter()
            .map(|p| AppPathBuf::parse(p, cmdr_fs::app_path::PathFlavor::Posix).expect("an app path"))
            .collect()
    }

    fn texts(paths: &[&str]) -> Vec<String> {
        paths.iter().map(|p| (*p).to_string()).collect()
    }

    /// What the end owes, as the ledger sees it: something it only carries.
    const OWED: &str = "tell Explorer";

    fn noted(paths: &[&str]) -> CutPastes<&'static str> {
        let mut ledger = CutPastes::default();
        ledger.note_read(&texts(paths), Some(OWED));
        ledger
    }

    #[test]
    fn a_move_of_the_cut_paths_claims_them_and_settles_with_what_it_owes() {
        let mut ledger = noted(&["/a/x", "/a/y"]);
        assert_eq!(
            ledger.claim(&OperationId::from_wire("op-1"), &app(&["/a/y", "/a/x"])),
            Claimed::Pending
        );
        assert_eq!(ledger.settle(&OperationId::from_wire("op-1"), true), Some(OWED));
        assert_eq!(
            ledger.settle(&OperationId::from_wire("op-1"), true),
            None,
            "settles once"
        );
    }

    #[test]
    fn a_move_of_other_paths_claims_nothing() {
        let mut ledger = noted(&["/a/x", "/a/y"]);
        assert_eq!(
            ledger.claim(&OperationId::from_wire("op-1"), &app(&["/a/x"])),
            Claimed::No
        );
        assert_eq!(
            ledger.claim(&OperationId::from_wire("op-2"), &app(&["/a/x", "/a/y"])),
            Claimed::Pending,
            "the cut stays claimable"
        );
    }

    #[test]
    fn a_copy_on_the_clipboard_is_nothing_to_claim() {
        let mut ledger = noted(&["/a/x"]);
        ledger.note_read(&texts(&["/a/x"]), None);
        assert_eq!(
            ledger.claim(&OperationId::from_wire("op-1"), &app(&["/a/x"])),
            Claimed::No
        );
    }

    #[test]
    fn one_cut_is_claimed_by_one_move() {
        let mut ledger = noted(&["/a/x"]);
        assert_eq!(
            ledger.claim(&OperationId::from_wire("op-1"), &app(&["/a/x"])),
            Claimed::Pending
        );
        assert_eq!(
            ledger.claim(&OperationId::from_wire("op-2"), &app(&["/a/x"])),
            Claimed::No
        );
    }

    #[test]
    fn a_move_that_left_something_behind_tells_nobody() {
        let mut ledger = noted(&["/a/x"]);
        assert_eq!(
            ledger.claim(&OperationId::from_wire("op-1"), &app(&["/a/x"])),
            Claimed::Pending
        );
        assert_eq!(ledger.settle(&OperationId::from_wire("op-1"), false), None);
        assert_eq!(
            ledger.settle(&OperationId::from_wire("op-1"), true),
            None,
            "the claim went with the first settle"
        );
    }

    /// A one-file rename can end before its start returns and claims.
    #[test]
    fn a_move_that_ended_before_its_claim_settles_at_the_claim() {
        let mut ledger = noted(&["/a/x"]);
        assert_eq!(ledger.settle(&OperationId::from_wire("op-1"), true), None);
        assert_eq!(
            ledger.claim(&OperationId::from_wire("op-1"), &app(&["/a/x"])),
            Claimed::AlreadyEnded(Some(OWED))
        );

        let mut ledger = noted(&["/a/x"]);
        assert_eq!(ledger.settle(&OperationId::from_wire("op-2"), false), None);
        assert_eq!(
            ledger.claim(&OperationId::from_wire("op-2"), &app(&["/a/x"])),
            Claimed::AlreadyEnded(None)
        );
    }
}
