//! A session with a working copy: what's kept, what's going on, and what a person sees of it. What each
//! event does to it: `editing/rules.rs`.

mod rules;

use std::time::Duration;

use cmdr_fs::volume::host::same_place::PlaceLook;
use serde::{Deserialize, Serialize};

use super::Opening;
use super::vocabulary::{
    ConflictAbout, Effect, EndHow, OriginalState, Refusal, RemoteFile, Settings, Status, UnsentReason,
};
use crate::ids::{ContentHash, LogEntryId, Millis, Ticket};
use crate::local_name::LocalName;

/// How long a dormant session waits for a save before it ends.
const STALE_AFTER: Duration = Duration::from_secs(3 * 24 * 3_600);

/// Whether the list shows a session.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) enum Listing {
    Listed,
    /// Opened in this run in a way that shows it only from its first save.
    FromFirstSave,
    /// A launch found nothing unsent. Listed from its next save, and ends if none comes.
    Dormant {
        since: Millis,
    },
}

impl Listing {
    pub(super) fn goes_stale_at(self) -> Option<Millis> {
        let Self::Dormant { since } = self else { return None };
        let stale_after = u64::try_from(STALE_AFTER.as_millis()).unwrap_or(u64::MAX);
        Some(Millis(since.0.saturating_add(stale_after)))
    }
}

/// The server file as we last read or wrote it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Synced<L> {
    pub(crate) look: L,
    pub(crate) hash: ContentHash,
}

/// The facts that outlive a crash: the record's content.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Kept<L> {
    pub(crate) file: RemoteFile,
    pub(crate) local_name: LocalName,
    pub(crate) log_entry: LogEntryId,
    pub(crate) listing: Listing,
    /// The person's (or the interruption rule's) choice for this file. `None` follows the setting.
    auto_upload: Option<bool>,
    /// It was the rule's doing ([`super::Notice::SwitchedToManual`]), and nobody chose since.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub(super) turned_manual: bool,
    pub(crate) synced: Synced<L>,
    /// What the file held when it was first opened: what the kept original holds.
    first: ContentHash,
    pub(crate) original: OriginalState,
    /// What we sent without hearing whether it landed. Written before each upload starts, so after a
    /// crash or a dropped connection our own bytes on the server are told from someone else's.
    maybe_landed: Vec<ContentHash>,
    /// The working copy is being replaced by the server's version, so after a crash it may hold one
    /// newer than `synced`.
    taking_servers: bool,
    /// Saves the server doesn't have, as far as we saw.
    saves: u32,
    /// When the server last took something from this session. `Some` means it has a log entry.
    pub(super) saved_at: Option<Millis>,
    pub(crate) owner_changed: bool,
    pub(crate) attributes_unsure: bool,
    /// The place `file` is on, where it tells. Another one under the same volume id is no server of
    /// this session's. ❗ A record from before it was kept has none, and gets one with the next save.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) place: Option<PlaceLook>,
}

/// Who started an upload. Only an automatic one is ever interrupted.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum By {
    Auto,
    Person,
}

/// Something to get onto the server.
#[derive(Debug, Clone, PartialEq)]
enum Job<L> {
    /// The working copy, over the server file. `agreed` is the version a person was shown and said to
    /// replace; without one, only the version we last read or wrote is replaced.
    Edit { by: By, agreed: Option<L> },
    /// The working copy, as a new file.
    EditAsNewFile,
    /// The original, over the server file. Always a person's doing. `copy` is what the working copy held as
    /// they asked: the one version that may go to the Trash for it, however long this takes.
    PutBack { agreed: Option<L>, copy: ContentHash },
}

impl<L> Kept<L> {
    /// Whether an undo would change nothing: the server certainly holds the original.
    pub(super) fn is_undone(&self) -> bool {
        self.is_sure() && self.synced.hash == self.first
    }

    /// Whether the server certainly holds what `synced` says we left there, or someone replaced it.
    fn is_sure(&self) -> bool {
        self.maybe_landed.is_empty() && !self.taking_servers
    }
}

impl<L> Job<L> {
    const BY_PERSON: Self = Self::Edit {
        by: By::Person,
        agreed: None,
    };

    fn is_auto(&self) -> bool {
        matches!(self, Self::Edit { by: By::Auto, .. })
    }

    fn about(&self) -> About {
        match self {
            Self::Edit { .. } | Self::EditAsNewFile => About::Edit,
            Self::PutBack { copy, .. } => About::PutBack { copy: *copy },
        }
    }

    /// The person asked for it too, so a newer save no longer interrupts it.
    fn promote(&mut self) {
        if let Self::Edit { by, .. } = self {
            *by = By::Person;
        }
    }
}

/// [`ConflictAbout`], with what [`Job::PutBack`] has to go on with.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum About {
    Edit,
    PutBack { copy: ContentHash },
}

impl About {
    /// ❌ No `From` on [`ConflictAbout`]: that ties the vocabulary's module to this one.
    fn shown(self) -> ConflictAbout {
        match self {
            Self::Edit => ConflictAbout::Edit,
            Self::PutBack { .. } => ConflictAbout::PutBack,
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
struct Upload<L> {
    ticket: Ticket,
    job: Job<L>,
    hash: ContentHash,
    /// Of [`Kept::saves`], how many it carries.
    saves: u32,
    done: u64,
    total: u64,
    /// Its content was in [`Kept::maybe_landed`] before it started, so an answer that it didn't land
    /// says nothing about the earlier try.
    tried_before: bool,
    cancel: Option<CancelWhy>,
    /// What to do once it answers, before anything automatic.
    then: Option<Then>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum CancelWhy {
    NewerSave,
    Asked,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Then {
    UploadNow,
    /// As [`Job::PutBack`].
    PutBack {
        copy: ContentHash,
    },
    KeepForLater,
}

/// What a reload is for, which says where it goes on.
#[derive(Debug, Clone, PartialEq)]
enum ReloadFor<L> {
    /// "Use the server's version". If that can't be done, back to the conflict.
    Answer { met: Ticket, server: L, about: About },
    /// The original is on the server, and the copy follows. If it can't, its edit is held.
    PutBack,
    /// The person opened a file nobody changed here and someone changed there. If it can't be fetched,
    /// the copy opens as it is.
    Reopen { original: OriginalState },
}

/// Something at the server's address that isn't known to be the server.
#[derive(Debug, Clone, PartialEq)]
struct OtherPlace {
    seen: Ticket,
    look: PlaceLook,
}

/// The one thing going on between the session and the server, or the Trash.
#[derive(Debug, Clone, PartialEq)]
enum Lane<L> {
    Idle,
    /// Snapshotting what a job will send.
    Preparing {
        read: Ticket,
        job: Job<L>,
    },
    Uploading(Upload<L>),
    /// The server file changed, and it may be by our own hand: reading it to know.
    Checking {
        check: Ticket,
        job: Job<L>,
        met: Ticket,
        server: L,
    },
    /// The server is away. The job goes on once it's back.
    Waiting {
        job: Job<L>,
        /// What answers in its stead.
        other: Option<OtherPlace>,
    },
    Conflict {
        met: Ticket,
        server: L,
        about: About,
    },
    Refused(Refusal),
    /// Replacing the working copy.
    Reloading {
        reload: Ticket,
        why: ReloadFor<L>,
    },
    Ending {
        end: Ticket,
    },
}

/// Why a kept edit doesn't upload by itself, though the file is on automatic.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Hold {
    LastRun,
    Later,
    /// The copy is empty and the server's file isn't, which a person has to mean.
    Emptied,
}

/// What the person is after.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Goal {
    KeepEditing,
    StopOnceSaved,
    StopAndTrash(Doomed),
}

/// Which edit may go to the Trash: the one that was there when the person said so.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Doomed {
    /// A save may have come that nobody has read yet. This read says.
    Asked(Ticket),
    This(ContentHash),
    /// It couldn't be read.
    Unreadable,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Settling {
    timer: Ticket,
    /// The first touch no read has covered yet: what caps the wait.
    since: Millis,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Noticing {
    read: Ticket,
    /// It was to send, until something else came first, so it leaves a snapshot.
    keeps: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub(super) struct Editing<L> {
    pub(super) kept: Kept<L>,
    /// The newest content seen in the working copy, and the read that saw it.
    copy: ContentHash,
    seen: Ticket,
    /// A quiet period that's running.
    settling: Option<Settling>,
    /// A read that nothing but noticing a save waits for.
    noticing: Option<Noticing>,
    lane: Lane<L>,
    interruptions: u8,
    hold: Option<Hold>,
    /// The person was shown [`Hold::Emptied`] and said to send it. Until the next save.
    is_empty_meant: bool,
    /// Whether a save goes up by itself, as of the last step: the settings are the caller's.
    pub(super) sends_by_itself: bool,
    goal: Goal,
    next_ticket: u64,
}

impl<L: Clone + PartialEq> Editing<L> {
    pub(super) fn opened(opening: Opening, synced: Synced<L>, original: OriginalState) -> Self {
        let hash = synced.hash;
        Self::idle(
            Kept {
                file: opening.file,
                local_name: opening.local_name,
                log_entry: opening.log_entry,
                listing: if opening.listed {
                    Listing::Listed
                } else {
                    Listing::FromFirstSave
                },
                auto_upload: None,
                turned_manual: false,
                synced,
                first: hash,
                original,
                maybe_landed: Vec::new(),
                taking_servers: false,
                saves: 0,
                saved_at: None,
                owner_changed: false,
                attributes_unsure: false,
                place: opening.place,
            },
            hash,
        )
    }

    pub(super) fn unrecognized(&self) -> Option<(Ticket, &PlaceLook)> {
        match &self.lane {
            Lane::Waiting { other: Some(other), .. } => Some((other.seen, &other.look)),
            _ => None,
        }
    }

    pub(super) fn is_stopping(&self) -> bool {
        self.goal != Goal::KeepEditing
    }

    fn idle(kept: Kept<L>, copy: ContentHash) -> Self {
        Self {
            kept,
            copy,
            seen: Ticket(0),
            settling: None,
            noticing: None,
            lane: Lane::Idle,
            interruptions: 0,
            hold: None,
            is_empty_meant: false,
            sends_by_itself: false,
            goal: Goal::KeepEditing,
            next_ticket: 1,
        }
    }

    /// At launch: an unsent edit waits for the person, anything else goes dormant or ends. ❌ Never an
    /// upload.
    pub(super) fn restore(mut kept: Kept<L>, copy: Option<ContentHash>, now: Millis) -> (Self, Vec<Effect<L>>) {
        let Some(copy) = copy else {
            // The caller already looked for an edit in the snapshots, so there's none to be unsure about.
            kept.maybe_landed.clear();
            kept.taking_servers = false;
            let copy = kept.synced.hash;
            return Self::idle(kept, copy).ending();
        };
        let mut editing = Self::idle(kept, copy);
        if editing.is_dirty() {
            editing.hold = Some(Hold::LastRun);
            editing.kept.listing = Listing::Listed;
            editing.kept.saves = editing.kept.saves.max(1);
            return (editing, vec![Effect::SaveRecord]);
        }
        let mut effects = vec![Effect::SaveRecord];
        let since = match editing.kept.listing {
            // A clock that went back must not keep it for years.
            Listing::Dormant { since } => since.min(now),
            Listing::Listed | Listing::FromFirstSave => {
                if editing.kept.original == OriginalState::Kept {
                    let log_entry = editing.kept.log_entry.clone();
                    effects.push(Effect::ReleaseOriginal { log_entry });
                }
                now
            }
        };
        editing.kept.listing = Listing::Dormant { since };
        if editing.is_stale(now) {
            return editing.ending();
        }
        (editing, effects)
    }

    fn ending(mut self) -> (Self, Vec<Effect<L>>) {
        let (end, saved, how) = (self.ticket(), self.kept.synced.hash, EndHow::OnlyIfSaved);
        self.lane = Lane::Ending { end };
        (self, vec![Effect::EndSession { end, saved, how }])
    }

    fn is_stale(&self, now: Millis) -> bool {
        self.kept.listing.goes_stale_at().is_some_and(|at| at <= now)
    }

    pub(super) fn auto(&self, settings: &Settings) -> bool {
        self.kept.auto_upload.unwrap_or(settings.auto_upload)
    }

    /// Whether the server may hold something else than the newest content we saw.
    fn is_dirty(&self) -> bool {
        self.copy != self.kept.synced.hash || !self.kept.is_sure()
    }

    /// Whether [`Kept::synced`] is certainly what we last left on the server, for the tests' books.
    #[cfg(test)]
    pub(super) fn is_sure(&self) -> bool {
        self.kept.is_sure()
    }

    /// Whether an edit is known that the server lacks: what a person may be told. ❌ Never on a touch alone:
    /// opening a file touches it too.
    pub(super) fn has_unsent(&self) -> bool {
        self.is_dirty() || matches!(self.lane, Lane::Refused(Refusal::Copy(_)))
    }

    /// [`Self::has_unsent`], or a touch nobody has read yet, which may be a save.
    pub(super) fn may_have_unsent(&self) -> bool {
        self.has_unsent()
            || self.settling.is_some()
            || self.noticing.is_some()
            || matches!(self.lane, Lane::Preparing { .. })
    }

    /// Nothing is going on, and no edit is known, so another version may take the copy's place. A touch
    /// nobody has read is no reason against it: ❗ the swap names what the copy held
    /// (`Effect::ReloadCopy::instead_of`), so a save in there stays.
    fn is_at_rest(&self) -> bool {
        self.lane == Lane::Idle && !self.has_unsent() && self.noticing.is_none()
    }

    pub(super) fn is_busy(&self) -> bool {
        match self.lane {
            Lane::Preparing { .. }
            | Lane::Uploading(_)
            | Lane::Checking { .. }
            | Lane::Reloading { .. }
            | Lane::Ending { .. } => true,
            Lane::Idle | Lane::Waiting { .. } | Lane::Conflict { .. } | Lane::Refused(_) => false,
        }
    }

    pub(super) fn status(&self) -> Status<L> {
        match &self.lane {
            // The read that says whether there's a save at all.
            Lane::Preparing { job, .. } if job.is_auto() => self.at_rest(),
            Lane::Preparing { .. } | Lane::Checking { .. } => Status::Uploading { done: 0, total: 0 },
            Lane::Uploading(upload) if upload.cancel == Some(CancelWhy::NewerSave) => Status::Settling,
            Lane::Uploading(upload) => Status::Uploading {
                done: upload.done,
                total: upload.total,
            },
            Lane::Waiting { other: None, .. } => Status::Waiting,
            Lane::Waiting { other: Some(other), .. } => Status::Unrecognized { place: other.seen },
            Lane::Conflict { met, server, about } => Status::Conflict {
                conflict: *met,
                server: server.clone(),
                about: about.shown(),
            },
            Lane::Refused(why) => Status::Refused(*why),
            Lane::Reloading { .. } => Status::Reloading,
            Lane::Ending { .. } => Status::Ending,
            Lane::Idle => self.at_rest(),
        }
    }

    /// The status by the books, whatever a touch that nobody has read yet turns out to be.
    fn at_rest(&self) -> Status<L> {
        if !self.is_dirty() {
            return match self.kept.saved_at {
                Some(at) => Status::Saved { at },
                None => Status::Clean,
            };
        }
        if self.sends_by_itself {
            return Status::Settling;
        }
        Status::Unsent {
            saves: self.kept.saves.max(1),
            reason: match self.hold {
                Some(Hold::LastRun) => UnsentReason::KeptFromLastRun,
                Some(Hold::Later) => UnsentReason::KeptForLater,
                Some(Hold::Emptied) => UnsentReason::Emptied,
                None => UnsentReason::Manual,
            },
        }
    }

    pub(super) fn awaits_server(&self) -> bool {
        matches!(self.lane, Lane::Waiting { .. })
    }

    fn is_trashing(&self) -> bool {
        matches!(self.goal, Goal::StopAndTrash(_))
    }

    fn ticket(&mut self) -> Ticket {
        let ticket = Ticket(self.next_ticket);
        self.next_ticket += 1;
        ticket
    }
}
