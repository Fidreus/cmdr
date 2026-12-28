//! A volume delete that rides out a server going away (`delete/DETAILS.md` §
//! "Waiting out a dropped share").
//!
//! The walk's reads are safe to run twice, so they go through
//! [`through_outages`] as they are. A delete isn't: a delete whose reply the
//! drop swallowed may have gone through, and during the outage another client
//! may have put a different file at that path. So each entry's delete waits on
//! its own loop here, and every attempt after a wait first re-checks the entry
//! against what the walk listed:
//!
//! - **Gone**: the delete that the drop cut off went through (or someone else
//!   removed it). It counts as deleted. A first try's `NotFound`, with no wait
//!   before it, is someone else's doing: [`Removed::AlreadyGone`], done but
//!   unjournaled, and only once the link-aware probe agrees (`already_gone.rs`).
//! - **Not what the walk listed** (another kind, or a file of another size or date, or
//!   a size the walk never learned): someone else's file. It stays, and the
//!   delete stops on [`WriteOperationError::ChangedWhileDisconnected`].
//! - **The same**: deleted again with the same non-recursive `delete` (a
//!   folder's `delete_directory`), ❌ never escalated to a recursive one.
//!
//! Before that, the folders on its way are asked about (`after_a_wait.rs`), since the wait is where one
//! of them can have become a link. Several entries can be at this at once; what they share is
//! `run.rs`.

use cmdr_fs::app_path::AppPath;
use std::future::Future;
use std::sync::Arc;
use std::time::Duration;

use super::super::state::WriteOperationState;
use super::super::transfer::retry::WaitBudget;
use super::super::transfer::volume::{PathRole, failed_path_text, map_failure_after_wait};
use super::super::transfer::volume_outage::{
    LostConnection, OutageEnd, OutageFailure, StartedOn, cancelled, last_look, lost_connection, run_again,
    through_outages,
};
use super::super::types::WriteOperationError;
use super::after_a_wait::WayStop;
use super::run::DeleteRun;
use crate::removal::ends_the_sweep;
use cmdr_fs::entry::FileEntry;
use cmdr_fs::log_private::LogPrivate;
use cmdr_fs::volume::{ConnectionState, EntryKind, Volume, VolumeError};

/// What the walk saw of an entry, which a delete re-run after a wait must
/// still see before it deletes again.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Listed {
    pub(super) kind: EntryKind,
    /// A file's size as listed. `None` when the walk never learned it, and
    /// then a re-run after a wait can't prove the file is the same one: it's
    /// left and reported, ❌ never deleted on its name alone.
    pub(super) size: Option<u64>,
    /// A file's date as listed, in Unix seconds, where the walk learned one.
    pub(super) modified_at: Option<u64>,
}

impl Listed {
    /// What `entry`, a row or a stat, says of itself. A size and a date only of a file: a link's are
    /// its target's on some servers.
    pub(super) fn of(entry: &FileEntry) -> Self {
        let kind = EntryKind::of(entry);
        let file = (kind == EntryKind::File).then_some(entry);
        Self {
            kind,
            size: file.and_then(|file| file.size),
            modified_at: file.and_then(|file| file.modified_at),
        }
    }

    /// `kind`, with nothing else known.
    pub(super) fn only(kind: EntryKind) -> Self {
        Self {
            kind,
            size: None,
            modified_at: None,
        }
    }
}

/// Why one entry's delete stopped the operation.
#[derive(Debug)]
pub(super) enum EntryStop {
    /// The person cancelled while the delete waited for the share.
    Cancelled,
    /// After a wait, the entry wasn't the one the walk listed. Left alone.
    Changed,
    /// The delete failed for good: refused, or the outage outlasted the wait
    /// (`lost` says what the wait learned about the connection).
    Failed {
        error: VolumeError,
        lost: Option<LostConnection>,
    },
    /// Something asked right before it went keeps it: a folder on its way that's a link by now, or
    /// a lock.
    Kept(WriteOperationError),
    /// Another entry ended the run, so this one didn't go, or not again. Nothing to report.
    RunOver,
}

impl EntryStop {
    /// The typed error the delete reports for this stop at `path` on `volume`.
    pub(super) fn into_error(self, path: &AppPath, volume: &dyn Volume) -> WriteOperationError {
        match self {
            Self::Kept(error) => error,
            Self::Cancelled | Self::RunOver => WriteOperationError::Cancelled {
                message: "Operation cancelled by user".into(),
            },
            Self::Changed => WriteOperationError::ChangedWhileDisconnected {
                path: failed_path_text(path),
                volume_name: volume.name().to_owned(),
            },
            Self::Failed { error, lost } => map_failure_after_wait(path, PathRole::Source, error, lost),
        }
    }
}

/// How an entry's delete ended well.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Removed {
    /// Deleted: by this attempt, or by one an outage cut off (a re-check after
    /// the wait found it gone).
    Deleted,
    /// Already gone before this delete's first try, with no outage between
    /// the walk and it: someone else removed it (`already_gone.rs`). This
    /// operation removed nothing, so it gets no journal row.
    AlreadyGone,
}

impl Removed {
    /// An entry a look found gone: deleted when a delete of ours is still `unanswered`.
    fn gone(unanswered: bool) -> Self {
        if unanswered { Self::Deleted } else { Self::AlreadyGone }
    }
}

/// Where one entry's delete starts.
pub(super) enum Start {
    /// It was never sent, and whoever asks has cleared it (`DeleteRun::clear_to_go`).
    Now,
    /// It was sent already, in a batch whose call started on the given session, and this is what the
    /// server's answer for it was. The loop starts at the wait instead of deleting blind.
    Answered(VolumeError, StartedOn),
    /// The server refused it with this while others were on their way. Nothing went, and what's there
    /// may be another file by now: then this is why it stays.
    AskAgain(VolumeError),
}

/// What one try at an entry came to.
enum Tried {
    /// This try's delete took it.
    Went,
    /// Nothing was there any more.
    Gone,
    /// It didn't go this time, and it mustn't any more.
    Stops(EntryStop),
    /// It was sent, and the work stopped before the server said anything.
    StillOut,
    /// The server refused it, or didn't answer, from a call that started on the given session.
    /// `sent`: that call was the delete itself.
    Failed {
        error: VolumeError,
        started_on: StartedOn,
        sent: bool,
    },
}

/// How long a delete that's out may still answer once the work has stopped. A disk that has to spin
/// up first does within it, while a backend's own limit can be ten minutes (WebDAV).
const ANSWERS_AFTER_A_STOP: Duration = Duration::from_secs(15);

impl DeleteRun<'_> {
    /// Deletes the entry at `path`, which the walk listed as `listed`, waiting out any outage of
    /// the volume on the way.
    ///
    /// ❗ A delete sent AGAIN is a new one, so it's asked everything first: whether the run is
    /// over, stopped, or paused, whether the folders on its way are still folders, and whether it's
    /// still what the walk listed. ❌ And one that's out isn't dropped for what happens around it:
    /// only its answer says whether the entry is gone. A Cancel alone puts a limit on the wait
    /// ([`Self::answer_in_time`]), and then the person hears that some never answered.
    pub(super) async fn delete_entry(
        &self,
        path: &AppPath,
        listed: Listed,
        start: Start,
    ) -> Result<Removed, EntryStop> {
        // A delete went out and its answer never came, so the entry may be gone by this run's hand.
        let mut unanswered = false;
        let ended = self.see_through(path, listed, start, &mut unanswered).await;
        if ended.is_err() && unanswered {
            self.state.endings.delete_unanswered();
            log::warn!(
                target: "delete",
                "{} was sent and never answered, and the delete ended before the server could say whether it went",
                LogPrivate::path(path)
            );
        }
        ended
    }

    async fn see_through(
        &self,
        path: &AppPath,
        listed: Listed,
        start: Start,
        unanswered: &mut bool,
    ) -> Result<Removed, EntryStop> {
        let budget = WaitBudget::new();
        let mut looks_first = false;
        let mut holds_back = None;
        let mut answered = None;
        let mut refused = None;
        match start {
            Start::Now => {}
            Start::Answered(error, started_on) => {
                *unanswered = error.transport_fault().is_some();
                answered = Some((error, started_on));
            }
            Start::AskAgain(error) => {
                looks_first = true;
                refused = Some(error);
            }
        }
        loop {
            let (error, started_on) = match answered.take() {
                Some(answer) => answer,
                None => match self.try_once(path, listed, looks_first).await {
                    Tried::Went => return Ok(Removed::Deleted),
                    // The look saw it a moment ago, so the delete that took it is the
                    // unanswered one, or someone else's.
                    Tried::Gone => return Ok(Removed::gone(*unanswered)),
                    Tried::Stops(stop @ (EntryStop::RunOver | EntryStop::Cancelled)) => {
                        return self.ended(path, *unanswered, stop).await;
                    }
                    Tried::Stops(stop) => {
                        return Err(match (stop, refused) {
                            (EntryStop::Changed, Some(error)) => EntryStop::Failed { error, lost: None },
                            (stop, _) => stop,
                        });
                    }
                    Tried::StillOut => {
                        *unanswered = true;
                        return self.ended(path, true, EntryStop::Cancelled).await;
                    }
                    Tried::Failed {
                        error,
                        started_on,
                        sent,
                    } => {
                        if sent && !matches!(error, VolumeError::Cancelled(_)) {
                            // A refusal is about an entry that's still there, whatever went out before.
                            *unanswered = error.transport_fault().is_some();
                        }
                        (error, started_on)
                    }
                },
            };
            if !looks_first && matches!(error, VolumeError::NotFound(_)) && is_gone(self.volume.as_ref(), path).await {
                return Ok(Removed::AlreadyGone);
            }
            if matches!(error, VolumeError::Cancelled(_)) {
                return self.ended(path, *unanswered, EntryStop::Cancelled).await;
            }
            if error.transport_fault().is_some() && holds_back.is_none() {
                holds_back = Some(self.unsettled());
            }
            match self.unless_over(self.wait(&error, &started_on, &budget)).await {
                Some(OutageEnd::Back) => {
                    looks_first = true;
                    refused = None;
                }
                Some(OutageEnd::Cancelled) => return self.ended(path, *unanswered, EntryStop::Cancelled).await,
                Some(ended @ (OutageEnd::GaveUp { .. } | OutageEnd::NotWaitable)) => {
                    let lost = lost_connection(ended, &error, &[self.volume]);
                    return Err(EntryStop::Failed { error, lost });
                }
                None if error.transport_fault().is_none() => return Err(EntryStop::Failed { error, lost: None }),
                None => return self.ended(path, *unanswered, EntryStop::RunOver).await,
            }
        }
    }

    /// One try: the delete, after a look when it goes again (`looks_first`).
    ///
    /// ❗ Those that go again do so one at a time. A server that hung up on so many at once would do it
    /// again, and one that turns out to be somebody else's file ends the run before the next one goes.
    async fn try_once(&self, path: &AppPath, listed: Listed, looks_first: bool) -> Tried {
        let _turn;
        if looks_first {
            let Some(turn) = self.unless_over(self.goes_again.lock()).await else {
                return Tried::Stops(EntryStop::RunOver);
            };
            _turn = turn;
            match self.unless_over(self.look_again(path, listed)).await {
                None => return Tried::Stops(EntryStop::RunOver),
                Some(Err(LookStop::Cancelled)) => return Tried::Stops(EntryStop::Cancelled),
                Some(Err(LookStop::Kept(error))) => return Tried::Stops(EntryStop::Kept(error)),
                Some(Err(LookStop::Failed(error, started_on))) => {
                    return Tried::Failed {
                        error,
                        started_on,
                        sent: false,
                    };
                }
                Some(Ok(Recheck::Changed)) => return Tried::Stops(EntryStop::Changed),
                Some(Ok(Recheck::Gone)) => return Tried::Gone,
                Some(Ok(Recheck::Same)) => {}
            }
        }
        let started_on = StartedOn::now(&[self.volume]);
        match self.answer_in_time(self.send(path, listed)).await {
            None => Tried::StillOut,
            Some(Ok(())) => Tried::Went,
            Some(Err(VolumeError::NotFound(_))) if looks_first => Tried::Gone,
            Some(Err(error)) => Tried::Failed {
                error,
                started_on,
                sent: true,
            },
        }
    }

    /// One delete, sent now.
    async fn send(&self, path: &AppPath, listed: Listed) -> Result<(), VolumeError> {
        let cancel = Some(&self.state.backend_cancel);
        // ❗ A walked folder goes as a folder: on an object store a markerless one
        // is gone with its last child, and a plain delete of its path would take
        // the file of its name instead (#510).
        if listed.kind == EntryKind::Directory {
            self.volume.delete_directory(path, cancel).await
        } else {
            self.volume.delete_with_cancel(path, cancel).await
        }
    }

    /// The answer to a request that's `out`. `None` when the work stopped and a server still hasn't
    /// said anything [`ANSWERS_AFTER_A_STOP`] later: it may do what it was asked all the same.
    ///
    /// ❗ Only for a server. A phone's or a disk's call answers by itself, and one dropped halfway can
    /// leave a phone's session broken.
    pub(super) async fn answer_in_time<T>(&self, out: impl Future<Output = T>) -> Option<T> {
        if !self.volume.backend_kind().is_server() {
            return Some(out.await);
        }
        let too_late = async {
            self.state.stop_work.cancelled().await;
            crate::rt::time::sleep(ANSWERS_AFTER_A_STOP).await;
        };
        tokio::select! {
            biased;
            answer = out => Some(answer),
            () = too_late => None,
        }
    }

    /// What a delete about to go AGAIN finds at `path`, once a Cancel or a Pause is through:
    /// first whether the way there still leads through folders, then the entry itself.
    /// ❗ On [`Recheck::Same`], send it before anything else is awaited.
    async fn look_again(&self, path: &AppPath, listed: Listed) -> Result<Recheck, LookStop> {
        loop {
            if self.state.stop_or_park_async().await {
                return Err(LookStop::Cancelled);
            }
            let started_on = StartedOn::now(&[self.volume]);
            let looking = async {
                match self.still_leads_to(path).await {
                    Ok(()) => {}
                    Err(WayStop::Changed(error)) => return Err(LookStop::Kept(error)),
                    Err(WayStop::Unanswered { error, .. }) if ends_the_sweep(&error) => {
                        return Err(LookStop::Failed(error, started_on.clone()));
                    }
                    Err(WayStop::Unanswered { folder, error }) => {
                        let error = map_failure_after_wait(&folder, PathRole::Source, error, None);
                        return Err(LookStop::Kept(error));
                    }
                }
                still_as_listed(self.volume.as_ref(), path, listed)
                    .await
                    .map_err(|error| LookStop::Failed(error, started_on.clone()))
            };
            let look = run_again(self.state, looking).await.ok_or(LookStop::Cancelled)??;
            // A Cancel or a Pause that came while it looked holds this delete too.
            if look == Recheck::Same && self.state.is_stopping_or_paused() {
                continue;
            }
            return Ok(look);
        }
    }

    /// The end of a delete that `stop` keeps from going (again). When it was sent and never
    /// answered, a server that's there says whether it went: a file this run deleted is
    /// counted and in the history, ❌ never left out because something else ended the run.
    async fn ended(&self, path: &AppPath, unanswered: bool, stop: EntryStop) -> Result<Removed, EntryStop> {
        if !unanswered {
            return Err(stop);
        }
        if self.volume.connection_state().is_some_and(ConnectionState::is_live) {
            // The folders first: below one that's a link by now, "nothing there" is the target's word.
            let look = async { self.still_leads_to(path).await.is_ok() && is_gone(self.volume.as_ref(), path).await };
            if last_look(self.state, OutageEnd::Cancelled, look).await == Some(true) {
                return Ok(Removed::Deleted);
            }
        }
        Err(stop)
    }
}

/// Why a look at an entry that's about to go again settled nothing.
enum LookStop {
    Cancelled,
    /// The way there changed, or the server wouldn't say what's on it.
    Kept(WriteOperationError),
    /// The server didn't answer, from a call that started on the given session.
    Failed(VolumeError, StartedOn),
}

/// Whether a first try's `NotFound` is a POSITIVE absence: the link-aware
/// probe agrees nothing is there. A backend whose delete follows a link answers
/// `NotFound` for a dangling one that's still there, and that link must stay
/// reported, ❌ never counted as done. One request, only on the failure path.
async fn is_gone(volume: &dyn Volume, path: &AppPath) -> bool {
    matches!(volume.entry_kind(path).await, Err(VolumeError::NotFound(_)))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Recheck {
    Same,
    Gone,
    Changed,
}

/// Whether the entry at `path` is still the one the walk listed.
async fn still_as_listed(volume: &dyn Volume, path: &AppPath, listed: Listed) -> Result<Recheck, VolumeError> {
    let kind = match volume.entry_kind(path).await {
        Ok(kind) => kind,
        Err(VolumeError::NotFound(_)) => return Ok(Recheck::Gone),
        Err(error) => return Err(error),
    };
    if kind != listed.kind {
        return Ok(Recheck::Changed);
    }
    if kind != EntryKind::File {
        // A folder's delete refuses while it holds anything, and a link's
        // removes the link alone: neither can take more than the walk saw.
        return Ok(Recheck::Same);
    }
    let Some(listed_size) = listed.size else {
        return Ok(Recheck::Changed);
    };
    match volume.get_metadata(path).await {
        Ok(entry) if entry.size == Some(listed_size) && may_be_of_that_date(volume, listed, &entry) => {
            Ok(Recheck::Same)
        }
        Ok(_) => Ok(Recheck::Changed),
        Err(VolumeError::NotFound(_)) => Ok(Recheck::Gone),
        Err(error) => Err(error),
    }
}

/// Whether nothing says that `now` was saved since the walk `listed` it. A missing date says nothing,
/// and epoch 0 is a server without one. Nor does an object store's: its listing gives another date than its stat.
fn may_be_of_that_date(volume: &dyn Volume, listed: Listed, now: &FileEntry) -> bool {
    let dated = |seconds: Option<u64>| seconds.filter(|seconds| *seconds > 0);
    match (dated(listed.modified_at), dated(now.modified_at)) {
        (Some(before), Some(now)) => before == now || volume.delete_batch_size().is_some(),
        _ => true,
    }
}

/// A walk read's failure through [`through_outages`]: the error plus what the
/// wait learned about the connection when it ended the read.
#[derive(Debug)]
pub(super) struct ReadStop {
    error: VolumeError,
    lost: Option<LostConnection>,
}

impl ReadStop {
    /// The typed error the delete reports for a read of `path` that stopped it.
    pub(super) fn into_error(self, path: &AppPath) -> WriteOperationError {
        map_failure_after_wait(path, PathRole::Source, self.error, self.lost)
    }
}

impl From<VolumeError> for ReadStop {
    fn from(error: VolumeError) -> Self {
        Self { error, lost: None }
    }
}

impl OutageFailure for ReadStop {
    fn volume_error(&self) -> &VolumeError {
        &self.error
    }

    fn into_cancelled(self) -> Self {
        cancelled().into()
    }

    fn with_lost_connection(mut self, lost: Option<LostConnection>) -> Self {
        self.lost = lost;
        self
    }
}

/// Runs one of the walk's reads (a listing, a type probe), waiting out an
/// outage of `volume` and running it again: a read is safe to run twice.
pub(super) async fn read_through_outages<T, F, Fut>(
    volume: &Arc<dyn Volume>,
    state: &Arc<WriteOperationState>,
    mut read: F,
) -> Result<T, ReadStop>
where
    F: FnMut() -> Fut,
    Fut: Future<Output = Result<T, VolumeError>>,
{
    through_outages(state, &[volume], || {
        let running = read();
        async move { running.await.map_err(ReadStop::from) }
    })
    .await
}
