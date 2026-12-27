//! The file opened again while its session is there, and the edit undone from the operation log: what
//! starts an edit of its own, with a log entry and an original to match.

use super::super::super::vocabulary::{Effect, OriginalState, ReloadFrom};
use super::super::{Lane, Listing, ReloadFor, Synced, Then};
use super::Run;
use crate::ids::LogEntryId;

impl<L: Clone + PartialEq> Run<'_, L> {
    pub(super) fn reopened(&mut self, listed: bool, bytes: u64, server: Option<(L, u64)>, log_entry: LogEntryId) {
        let is_quiet = self.s.lane == Lane::Idle && !self.s.may_have_unsent();
        if !is_quiet {
            self.s.kept.listing = Listing::Listed;
            self.effects.push(Effect::OpenInApp);
            return;
        }
        let newer = server.filter(|(look, _)| *look != self.s.kept.synced.look);
        let was_dormant = matches!(self.s.kept.listing, Listing::Dormant { .. });
        if newer.is_some() || was_dormant {
            // What's edited from here on is an edit of its own: its undo goes back to the file as it's
            // opened now, not to one from days ago, or from before someone else's change.
            self.let_go_of_original();
            let kept = &mut self.s.kept;
            kept.log_entry = log_entry;
            kept.original = OriginalState::Gone;
            kept.saved_at = None;
            kept.owner_changed = false;
            kept.attributes_unsure = false;
        }
        if listed {
            self.s.kept.listing = Listing::Listed;
        } else if was_dormant {
            self.s.kept.listing = Listing::FromFirstSave;
        }
        if let Some((_, bytes)) = newer {
            let original = OriginalState::for_a_file_of(bytes, self.settings);
            let instead_of = self.s.copy;
            return self.reload(ReloadFrom::Server, instead_of, ReloadFor::Reopen { original });
        }
        if was_dormant {
            self.start_afresh(OriginalState::for_a_file_of(bytes, self.settings));
        }
        self.effects.push(Effect::OpenInApp);
    }

    /// What the copy holds now is what this edit started from.
    pub(super) fn start_afresh(&mut self, original: OriginalState) {
        let kept = &mut self.s.kept;
        kept.first = kept.synced.hash;
        kept.original = original;
        if original == OriginalState::Kept {
            self.effects.push(Effect::KeepOriginal {
                log_entry: kept.log_entry.clone(),
                holds: kept.first,
            });
        }
    }

    pub(super) fn undone_elsewhere(&mut self, look: L, next_entry: LogEntryId) {
        let was_quiet = self.s.lane == Lane::Idle && !self.s.may_have_unsent();
        self.move_to_entry(next_entry);
        self.s.kept.saved_at = None;
        let first = self.s.kept.first;
        match &mut self.s.lane {
            // Its answer still says what the server holds. ❌ Not a word about the edit before that.
            Lane::Uploading(upload) => {
                upload.then = Some(Then::KeepForLater);
                self.s.kept.synced = Synced { look, hash: first };
                return;
            }
            Lane::Reloading { .. } | Lane::Ending { .. } => {
                self.s.kept.synced = Synced { look, hash: first };
                return;
            }
            // A check too: what the server holds is known now, and its job is the edit that was undone.
            Lane::Idle
            | Lane::Preparing { .. }
            | Lane::Checking { .. }
            | Lane::Waiting { .. }
            | Lane::Conflict { .. }
            | Lane::Refused(_) => {}
        }
        self.in_sync(look, first);
        if was_quiet {
            if self.s.is_dirty() {
                self.bring_back_original(self.s.copy);
            }
            return;
        }
        // The edit stays, and sending it by itself would undo the undo.
        self.clear_lane();
        self.keep_unsent();
    }

    /// Later saves go to `next`, and their undo is the same original.
    pub(super) fn move_to_entry(&mut self, next: LogEntryId) {
        let from = std::mem::replace(&mut self.s.kept.log_entry, next.clone());
        if self.s.kept.original == OriginalState::Kept {
            self.effects.push(Effect::MoveOriginal { from, to: next });
        }
    }
}
