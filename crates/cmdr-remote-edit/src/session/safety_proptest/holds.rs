//! What has to hold: after a late answer, after every event, and once everything has finished.

use super::*;

impl World {
    pub(super) fn late_answer(&mut self, n: prop::sample::Index) {
        if self.answered.is_empty() {
            return;
        }
        let ticket = self.answered[n.index(self.answered.len())];
        let (look, hash) = (999, hash(99));
        for event in [
            Event::QuietPeriodOver { timer: ticket },
            Event::UploadProgressed {
                upload: ticket,
                done: 7,
                total: 7,
            },
            Event::UploadEnded {
                upload: ticket,
                answer: UploadAnswer::Landed {
                    look,
                    owner_changed: true,
                    attributes_unsure: false,
                    next_entry: None,
                },
            },
            Event::UploadEnded {
                upload: ticket,
                answer: UploadAnswer::OriginalChanged { server: look },
            },
            Event::ServerChecked {
                check: ticket,
                answer: ServerCheck::Holds { look, hash },
            },
            Event::CopyReloaded {
                reload: ticket,
                answer: ReloadAnswer::FromServer { look, hash },
            },
            Event::EndAnswered {
                end: ticket,
                answer: EndAnswer::Ended,
            },
        ] {
            let (after, effects) = self.session.clone().step(event.clone(), Millis(2), &self.settings);
            assert_eq!(
                (after, effects),
                (self.session.clone(), Vec::new()),
                "a late {event:?} changed something"
            );
        }
    }

    /// What holds after every single event.
    pub(super) fn check(&mut self) {
        self.note_dormancy();
        if self.is_over() {
            return;
        }
        assert!(self.copy.is_some(), "a session without its working copy");
        if self.session.is_busy() {
            assert!(!self.going.is_empty(), "busy with nothing going on: {:?}", self.session);
        }
        if !self.session.is_listed() {
            let status = self.session.status();
            let needs_a_person = matches!(
                status,
                Status::Unsent { .. }
                    | Status::Waiting
                    | Status::Unrecognized { .. }
                    | Status::Conflict { .. }
                    | Status::Refused(_)
            );
            assert!(!needs_a_person, "{status:?}, and no list shows it");
        }
        assert!(
            self.known_place()
                .is_some_and(|known| self.ours_by_word.contains(&known)),
            "took another place for its own: {:?}",
            self.session
        );
        if self.session.awaits_server() {
            assert!(
                self.awaiting_server || self.going.contains(&Going::ServerBack),
                "waiting for a server nobody watches"
            );
        }
        // The books behind every "saved": what the session is sure the server holds is what it left there.
        if let Phase::Editing(editing) = &self.session.0
            && editing.is_sure()
        {
            assert_eq!(
                editing.kept.synced.hash,
                hash(self.ours),
                "sure of what never landed: {editing:?}"
            );
        }
        let is_noticed = !self.going.contains(&Going::Touch);
        if is_noticed && !self.session.may_have_unsent() {
            assert_eq!(
                self.copy,
                Some(self.ours),
                "reads as saved, and isn't: {:?}",
                self.session
            );
        }
    }

    /// Everything finishes, with a working network and no more surprises. `reads_first` is how the host
    /// answers: a read on the spot, before any timer.
    pub(super) fn come_to_rest(&mut self, reads_first: bool) {
        self.crash = None;
        self.there = self.known_place().unwrap_or(HOME);
        self.apply(Op::NetworkUp);
        for _ in 0..200 {
            if self.going.is_empty() {
                break;
            }
            let is_read = |going: &Going| matches!(going, Going::Read { .. });
            let read = self.going.iter().position(is_read).filter(|_| reads_first);
            self.finish(read.unwrap_or(0), Luck::Good);
            self.check();
        }
        assert!(self.going.is_empty(), "never comes to rest: {:?}", self.session);
        let status = self.session.status();
        let is_rest = match status {
            Status::Clean | Status::Saved { .. } | Status::Conflict { .. } | Status::Refused(_) | Status::Ended => true,
            Status::Unsent { reason, .. } => {
                reason != UnsentReason::Manual || !self.session.auto_uploads(&self.settings)
            }
            _ => false,
        };
        assert!(is_rest, "stuck in {status:?}: {:?}", self.session);
    }
}
