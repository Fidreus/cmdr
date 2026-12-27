//! Another version in the working copy's place, and the edit that was there: which one may go, and what
//! becomes of one that may not.

use super::super::super::vocabulary::{Effect, Notice, ReloadAnswer, ReloadFrom};
use super::super::{Goal, Hold, Lane, Listing, ReloadFor};
use super::Run;
use crate::ids::{ContentHash, Ticket};

impl<L: Clone + PartialEq> Run<'_, L> {
    /// `instead_of`: what the copy held when the person chose this. ❗ Never what it holds by now.
    pub(super) fn reload(&mut self, from: ReloadFrom, instead_of: ContentHash, why: ReloadFor<L>) {
        let reload = self.s.ticket();
        self.s.kept.taking_servers |= from == ReloadFrom::Server;
        self.s.lane = Lane::Reloading { reload, why };
        self.effects.push(Effect::ReloadCopy {
            reload,
            from,
            instead_of,
        });
    }

    pub(super) fn bring_back_original(&mut self, instead_of: ContentHash) {
        let from = ReloadFrom::Original(self.s.kept.log_entry.clone());
        self.reload(from, instead_of, ReloadFor::PutBack);
    }

    pub(super) fn copy_reloaded(&mut self, ticket: Ticket, answer: ReloadAnswer<L>) {
        if !matches!(&self.s.lane, Lane::Reloading { reload, .. } if *reload == ticket) {
            return;
        }
        let Lane::Reloading { why, .. } = std::mem::replace(&mut self.s.lane, Lane::Idle) else {
            return;
        };
        match answer {
            ReloadAnswer::FromServer { look, hash } => {
                self.s.copy = hash;
                self.in_sync(look, hash);
                if let ReloadFor::Reopen { original } = why {
                    self.start_afresh(original);
                    self.effects.push(Effect::OpenInApp);
                }
                self.wait_for_quiet(); // a save may have come right after the swap
            }
            ReloadAnswer::FromOriginal { hash } => {
                self.s.copy = hash;
                if !self.s.is_dirty() {
                    self.s.kept.saves = 0;
                }
                self.wait_for_quiet();
            }
            ReloadAnswer::CopyDiffers { hash } => self.copy_stays(hash, why),
            ReloadAnswer::NotReplaced(refusal) => {
                if matches!(why, ReloadFor::Reopen { .. }) {
                    // The copy is what it was, and so is what we know of the server.
                    self.s.kept.taking_servers = false;
                    if !self.s.is_trashing() {
                        self.effects.push(Effect::OpenInApp);
                    }
                    return;
                }
                if self.s.is_trashing() {
                    return;
                }
                self.s.goal = Goal::KeepEditing;
                self.s.kept.listing = Listing::Listed; // a dormant one may be here, undone from the log
                self.effects.push(Effect::Notify(Notice::Refused(refusal)));
                match why {
                    ReloadFor::Answer { met, server, about } => self.s.lane = Lane::Conflict { met, server, about },
                    // The original is back on the server. Sending the copy now would undo that.
                    ReloadFor::PutBack | ReloadFor::Reopen { .. } => self.s.hold = Some(Hold::Later),
                }
            }
        }
    }

    /// The copy wasn't replaced: it holds a save that came after the choice, or that nobody had read by then.
    fn copy_stays(&mut self, hash: ContentHash, why: ReloadFor<L>) {
        self.see(hash);
        match why {
            ReloadFor::Reopen { .. } => {
                self.s.kept.taking_servers = false;
                if !self.s.is_trashing() {
                    self.effects.push(Effect::OpenInApp);
                }
            }
            _ if self.s.is_trashing() => {}
            // The same question again, about an edit with this save in it.
            ReloadFor::Answer { met, server, about } => self.conflict(met, server, about),
            ReloadFor::PutBack => self.keep_unsent(),
        }
    }

    /// The edit stays, and only a person or a newer save sends it.
    pub(super) fn keep_unsent(&mut self) {
        self.s.goal = Goal::KeepEditing;
        self.s.hold = Some(Hold::Later);
        self.s.kept.listing = Listing::Listed;
    }
}
