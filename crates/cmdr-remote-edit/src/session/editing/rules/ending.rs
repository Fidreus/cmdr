//! Stopping, and the end: what's asked before a session goes, and what outlives it.

use super::super::super::vocabulary::{Effect, EndAnswer, EndHow, OriginalState, StopHow};
use super::super::{CancelWhy, Doomed, Goal, Lane, Listing};
use super::Run;
use crate::ids::Ticket;

impl<L: Clone + PartialEq> Run<'_, L> {
    pub(super) fn stop(&mut self, how: StopHow) {
        match how {
            StopHow::UploadFirst => {
                let is_blocked = matches!(self.s.lane, Lane::Conflict { .. }) && self.s.is_dirty();
                if is_blocked {
                    return;
                }
                self.s.goal = Goal::StopOnceSaved;
                self.sends_what_they_saw();
                match &mut self.s.lane {
                    Lane::Conflict { .. } | Lane::Refused(_) => self.s.lane = Lane::Idle,
                    Lane::Uploading(upload) if upload.cancel.is_none() => upload.job.promote(),
                    Lane::Preparing { job, .. } | Lane::Checking { job, .. } | Lane::Waiting { job, .. } => {
                        job.promote()
                    }
                    _ => {}
                }
            }
            StopHow::TrashEdit => {
                // It may take a while until it ends, so which edit this is about is settled now.
                self.s.goal = Goal::StopAndTrash(Doomed::This(self.s.copy));
                match &mut self.s.lane {
                    // Their answers decide what's left to trash.
                    Lane::Uploading(upload) => {
                        upload.then = None;
                        if upload.cancel.is_none() {
                            upload.cancel = Some(CancelWhy::Asked);
                            self.effects.push(Effect::CancelUpload { upload: upload.ticket });
                        }
                    }
                    Lane::Reloading { .. } | Lane::Ending { .. } => {}
                    _ => self.clear_lane(),
                }
                if self.s.settling.take().is_some() || self.s.noticing.is_some() {
                    self.s.goal = Goal::StopAndTrash(Doomed::Asked(self.look()));
                }
            }
        }
    }

    pub(super) fn end(&mut self, how: EndHow) {
        let end = self.s.ticket();
        self.s.lane = Lane::Ending { end };
        let saved = self.s.kept.synced.hash;
        self.effects.push(Effect::EndSession { end, saved, how });
    }

    /// A dormant session nobody saved in for days. The ending checks the copy once more, so a save the
    /// watcher missed wakes it instead.
    pub(super) fn end_if_stale(&mut self) {
        if self.s.lane == Lane::Idle && !self.s.may_have_unsent() && self.s.is_stale(self.now) {
            self.end(EndHow::OnlyIfSaved);
        }
    }

    pub(super) fn end_if_saved(&mut self) {
        if !self.s.has_unsent() && !self.s.is_busy() {
            self.clear_lane();
            self.end(EndHow::OnlyIfSaved);
        }
    }

    pub(super) fn end_answered(&mut self, ticket: Ticket, answer: EndAnswer) {
        if !matches!(&self.s.lane, Lane::Ending { end } if *end == ticket) {
            return;
        }
        self.s.lane = Lane::Idle;
        match answer {
            EndAnswer::Ended => {
                self.let_go_of_original();
                self.over = true;
            }
            EndAnswer::CopyDiffers { hash } => {
                self.see(hash);
                if self.s.is_trashing() {
                    self.keep_unsent();
                }
            }
            EndAnswer::NotEnded(why) => self.refuse(why),
        }
    }

    /// The original outlives the session for its undo, if there's anything to undo.
    pub(super) fn let_go_of_original(&mut self) {
        if self.s.kept.original != OriginalState::Kept {
            return;
        }
        let log_entry = self.s.kept.log_entry.clone();
        self.effects.push(match self.s.kept.saved_at {
            // Its hours run since it went dormant.
            Some(_) if matches!(self.s.kept.listing, Listing::Dormant { .. }) => return,
            Some(_) => Effect::ReleaseOriginal { log_entry },
            None => Effect::ClearOriginal { log_entry },
        });
    }
}
