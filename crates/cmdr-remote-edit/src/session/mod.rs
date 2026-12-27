//! One editing session: the pure reducer. [`Session::step`] is the only way it changes.
//!
//! Two things go on at once, and the types keep them apart: what the working copy does (`watch`,
//! `noticing`), and the ONE thing going on between us and the server or the disk (`Lane`). Every
//! lane that waits holds the ticket of the answer it waits for, so there's no uploading without an
//! upload. `DETAILS.md` § "The reducer".

mod editing;
mod vocabulary;

#[cfg(test)]
mod safety_proptest;
#[cfg(test)]
#[path = "session_test.rs"]
mod tests;

use cmdr_fs::volume::host::same_place::PlaceLook;
use serde::{Deserialize, Serialize};

use self::editing::{Editing, Listing, Synced};
pub use self::vocabulary::{
    Action, ConflictAbout, ConflictAnswer, CopyTrouble, Effect, EndAnswer, EndHow, Event, NewSession, Notice,
    OpenAnswer, OriginalState, QuitAnswer, ReadAnswer, Refusal, ReloadAnswer, ReloadFrom, RemoteFile, ServerCheck,
    Settings, Status, StopHow, UnsentReason, UploadAnswer, UploadSource, UploadTarget,
};
use crate::ids::{ContentHash, LogEntryId, Millis, Ticket};
use crate::local_name::LocalName;

/// One file being edited. `L` is the host's guarded look at the server file: opaque here, carried from
/// the answer that read it to the upload it guards.
#[derive(Debug, Clone, PartialEq)]
pub struct Session<L>(Phase<L>);

#[derive(Debug, Clone, PartialEq)]
enum Phase<L> {
    /// Downloading: no working copy anyone has seen, so nothing to lose.
    Opening(Opening),
    Editing(Box<Editing<L>>),
    Ended,
}

/// A session that's still downloading.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Opening {
    file: RemoteFile,
    pub(crate) local_name: LocalName,
    log_entry: LogEntryId,
    listed: bool,
    /// [`editing::Kept::place`].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    place: Option<PlaceLook>,
}

/// What a session's record holds. Written with `L` as the host serializes it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "state", rename_all = "camelCase")]
pub(crate) enum Record<L> {
    /// Still downloading, so there's no working copy. If there is one all the same, the store asks.
    Opening(Opening),
    /// The working copy may hold an edit.
    Editing(editing::Kept<L>),
}

impl<L: Clone + PartialEq> Session<L> {
    /// A new session, and the effects that open it.
    pub fn open(new: NewSession) -> (Self, Vec<Effect<L>>) {
        let opening = Opening {
            local_name: LocalName::of(&new.server_name),
            file: new.file,
            log_entry: new.log_entry,
            listed: new.listed,
            place: None,
        };
        (
            Self(Phase::Opening(opening)),
            vec![Effect::SaveRecord, Effect::Download],
        )
    }

    /// A session from its record, at launch. `copy` is what its working copy holds now, `None` for a
    /// missing one. One with an unsent edit waits for the person. One without goes dormant: the person's app
    /// may still have the copy open. A dormant one that went stale ends itself, and so does one with no copy.
    pub(crate) fn restore(record: Record<L>, copy: Option<ContentHash>, now: Millis) -> (Self, Vec<Effect<L>>) {
        match record {
            Record::Opening(_) => (Self(Phase::Ended), vec![Effect::DiscardFolder]),
            Record::Editing(kept) => {
                let (editing, effects) = Editing::restore(kept, copy, now);
                (Self(Phase::Editing(Box::new(editing))), effects)
            }
        }
    }

    /// What `event` does to this session: the next one, and what the host runs, in order.
    #[must_use]
    pub fn step(self, event: Event<L>, now: Millis, settings: &Settings) -> (Self, Vec<Effect<L>>) {
        match self.0 {
            Phase::Opening(opening) => opening.step(event, settings),
            Phase::Editing(editing) => {
                let before = editing.kept.clone();
                let (next, mut effects) = editing.step(event, now, settings);
                // First, so whatever the effects do, a crash finds a record that knows they were coming.
                if next.as_ref().is_some_and(|next| next.kept != before) {
                    effects.insert(0, Effect::SaveRecord);
                }
                (
                    Self(next.map_or(Phase::Ended, |next| Phase::Editing(Box::new(next)))),
                    effects,
                )
            }
            Phase::Ended => (Self(Phase::Ended), Vec::new()),
        }
    }

    /// What to write for [`Effect::SaveRecord`], `None` once it's over.
    pub(crate) fn to_record(&self) -> Option<Record<L>> {
        match &self.0 {
            Phase::Opening(opening) => Some(Record::Opening(opening.clone())),
            Phase::Editing(editing) => Some(Record::Editing(editing.kept.clone())),
            Phase::Ended => None,
        }
    }

    /// What a person sees.
    pub fn status(&self) -> Status<L> {
        match &self.0 {
            Phase::Opening(_) => Status::Opening,
            Phase::Editing(editing) => editing.status(),
            Phase::Ended => Status::Ended,
        }
    }

    /// The server file it edits. After "save mine as a copy", the copy. `None` once it's over.
    pub fn file(&self) -> Option<&RemoteFile> {
        match &self.0 {
            Phase::Opening(opening) => Some(&opening.file),
            Phase::Editing(editing) => Some(&editing.kept.file),
            Phase::Ended => None,
        }
    }

    /// What the working copy is called on this disk. `None` once it's over.
    pub fn local_name(&self) -> Option<&LocalName> {
        match &self.0 {
            Phase::Opening(opening) => Some(&opening.local_name),
            Phase::Editing(editing) => Some(&editing.kept.local_name),
            Phase::Ended => None,
        }
    }

    /// The operation log entry its landed saves belong to. `None` once it's over.
    pub fn log_entry(&self) -> Option<&LogEntryId> {
        match &self.0 {
            Phase::Opening(opening) => Some(&opening.log_entry),
            Phase::Editing(editing) => Some(&editing.kept.log_entry),
            Phase::Ended => None,
        }
    }

    /// Whether the list shows it.
    pub fn is_listed(&self) -> bool {
        match &self.0 {
            Phase::Opening(opening) => opening.listed,
            Phase::Editing(editing) => editing.kept.listing == Listing::Listed,
            Phase::Ended => false,
        }
    }

    /// Whether nothing was unsent at launch, and nothing was saved since: watched and unlisted. Its original
    /// is in its last hours, so it isn't in use for [`Originals::expire`](crate::Originals::expire).
    pub fn is_dormant(&self) -> bool {
        self.goes_stale_at().is_some()
    }

    /// When a dormant session ends, given an [`Event::TimeWentBy`] then. `None` for any other.
    pub fn goes_stale_at(&self) -> Option<Millis> {
        match &self.0 {
            Phase::Editing(editing) => editing.kept.listing.goes_stale_at(),
            Phase::Opening(_) | Phase::Ended => None,
        }
    }

    /// Whether its saves upload by themselves.
    pub fn auto_uploads(&self, settings: &Settings) -> bool {
        match &self.0 {
            Phase::Editing(editing) => editing.auto(settings),
            Phase::Opening(_) => settings.auto_upload,
            Phase::Ended => false,
        }
    }

    /// The version first opened, once there is one.
    pub fn original(&self) -> Option<OriginalState> {
        match &self.0 {
            Phase::Editing(editing) => Some(editing.kept.original),
            Phase::Opening(_) | Phase::Ended => None,
        }
    }

    /// The server file as this session last read or wrote it. `None` while it downloads.
    pub fn last_known(&self) -> Option<&L> {
        match &self.0 {
            Phase::Editing(editing) => Some(&editing.kept.synced.look),
            Phase::Opening(_) | Phase::Ended => None,
        }
    }

    /// What the server file held as [`Self::last_known`] saw it.
    pub fn last_known_content(&self) -> Option<&ContentHash> {
        match &self.0 {
            Phase::Editing(editing) => Some(&editing.kept.synced.hash),
            Phase::Opening(_) | Phase::Ended => None,
        }
    }

    /// What answers where the server was, while a person has to say whether it's theirs, and the ticket
    /// that names it ([`Status::Unrecognized`]).
    pub fn unrecognized(&self) -> Option<(Ticket, &PlaceLook)> {
        match &self.0 {
            Phase::Editing(editing) => editing.unrecognized(),
            Phase::Opening(_) | Phase::Ended => None,
        }
    }

    /// The place the file is on, as last seen. `None` where it doesn't tell.
    pub fn place(&self) -> Option<&PlaceLook> {
        match &self.0 {
            Phase::Opening(opening) => opening.place.as_ref(),
            Phase::Editing(editing) => editing.kept.place.as_ref(),
            Phase::Ended => None,
        }
    }

    /// Whether there's an undo to offer: an original is kept, and the server took something since that isn't it.
    pub fn can_put_back(&self) -> bool {
        self.has_undoable_entry() && !matches!(&self.0, Phase::Editing(editing) if editing.kept.is_undone())
    }

    /// Whether its log entry can be undone, a put-back that changes nothing included.
    pub fn has_undoable_entry(&self) -> bool {
        matches!(&self.0, Phase::Editing(editing) if editing.kept.original == OriginalState::Kept
            && editing.kept.saved_at.is_some())
    }

    /// Whether Cmdr stopped uploading this file's saves by itself, since they kept interrupting each other.
    pub fn turned_manual(&self) -> bool {
        matches!(&self.0, Phase::Editing(editing) if editing.kept.turned_manual)
    }

    /// Whether an upload left the server file with a different owner or group.
    pub fn owner_changed(&self) -> bool {
        matches!(&self.0, Phase::Editing(editing) if editing.kept.owner_changed)
    }

    /// Whether an upload may have left the server file open to other people, or without its tags, and
    /// nobody can tell.
    pub fn attributes_unsure(&self) -> bool {
        matches!(&self.0, Phase::Editing(editing) if editing.kept.attributes_unsure)
    }

    /// Whether the person stopped it, and it only ends what's going on: nobody sees its row for long.
    pub fn is_stopping(&self) -> bool {
        matches!(&self.0, Phase::Editing(editing) if editing.is_stopping())
    }

    /// Whether an edit is known that the server lacks: what a person may be told of, and what the quit
    /// question is about.
    pub fn has_unsent(&self) -> bool {
        matches!(&self.0, Phase::Editing(editing) if editing.has_unsent())
    }

    /// [`Self::has_unsent`], or the copy was touched and nobody has read it since. It may be a save, so what
    /// could lose one goes by this, or has it read first ([`Event::LookNow`]). ❌ Never tell a person by it.
    pub fn may_have_unsent(&self) -> bool {
        matches!(&self.0, Phase::Editing(editing) if editing.may_have_unsent())
    }

    /// Whether anybody still wants to know when the server is back ([`Effect::AwaitServer`]).
    pub fn awaits_server(&self) -> bool {
        matches!(&self.0, Phase::Editing(editing) if editing.awaits_server())
    }

    /// Whether something is going that ends by itself soon: an upload, a check, a reload, an ending.
    /// "Upload and quit" quits once no session is busy.
    pub fn is_busy(&self) -> bool {
        match &self.0 {
            Phase::Opening(_) => true,
            Phase::Editing(editing) => editing.is_busy(),
            Phase::Ended => false,
        }
    }
}

impl Opening {
    fn step<L: Clone + PartialEq>(mut self, event: Event<L>, settings: &Settings) -> (Session<L>, Vec<Effect<L>>) {
        let (look, hash, bytes) = match event {
            Event::Opened(OpenAnswer::Ready { look, hash, bytes }) => (look, hash, bytes),
            Event::Opened(OpenAnswer::NotOpened)
            | Event::Acted(Action::Stop(_))
            | Event::EndIfSaved
            | Event::Quitting(QuitAnswer::KeepForLater) => return (Session(Phase::Ended), vec![Effect::DiscardFolder]),
            Event::Reopened { listed, .. } => {
                // Its app starts anyway, once the copy is there.
                self.listed |= listed;
                return (Session(Phase::Opening(self)), Vec::new());
            }
            Event::PlaceSeen(place) => {
                // Written with what it's told before.
                self.place = Some(place);
                return (Session(Phase::Opening(self)), Vec::new());
            }
            _ => return (Session(Phase::Opening(self)), Vec::new()),
        };
        let original = OriginalState::for_a_file_of(bytes, settings);
        let mut effects = vec![Effect::SaveRecord];
        if original == OriginalState::Kept {
            effects.push(Effect::KeepOriginal {
                log_entry: self.log_entry.clone(),
                holds: hash,
            });
        }
        effects.push(Effect::OpenInApp);
        let editing = Editing::opened(self, Synced { look, hash }, original);
        (Session(Phase::Editing(Box::new(editing))), effects)
    }
}
