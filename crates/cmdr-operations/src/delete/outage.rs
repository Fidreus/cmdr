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
//! - **Not what the walk listed** (another kind, or a file of another size, or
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
    /// The server refused it while others were on their way. Nothing went, and what's there
    /// may be another file by now.
    AskAgain,
}

impl DeleteRun<'_> {
    /// Deletes the entry at `path`, which the walk listed as `listed`, waiting out any outage of
    /// the volume on the way.
    ///
    /// ❗ A delete sent AGAIN is a new one, so it's asked everything first: whether the run is
    /// over, stopped, or paused, whether the folders on its way are still folders, and whether it's
    /// still what the walk listed. ❌ And one that's out is never dropped, whatever happens
    /// around it: only its answer says whether the entry is gone.
    pub(super) async fn delete_entry(
        &self,
        path: &AppPath,
        listed: Listed,
        start: Start,
    ) -> Result<Removed, EntryStop> {
        let budget = WaitBudget::new();
        // A delete went out and its answer never came, so the entry may be gone by this run's hand.
        let mut unanswered = false;
        let mut looks_first = false;
        let mut holds_back = None;
        let mut answered = None;
        match start {
            Start::Now => {}
            Start::Answered(error, started_on) => {
                unanswered = error.transport_fault().is_some();
                answered = Some((error, started_on));
            }
            Start::AskAgain => looks_first = true,
        }
        loop {
            let (error, started_on) = match answered.take() {
                Some(answer) => answer,
                None => {
                    let look = if looks_first {
                        self.unless_over(self.look_again(path, listed)).await
                    } else {
                        Some(Ok(Recheck::Same))
                    };
                    match look {
                        None => return self.ended(path, unanswered, EntryStop::RunOver).await,
                        Some(Err(LookStop::Cancelled)) => {
                            return self.ended(path, unanswered, EntryStop::Cancelled).await;
                        }
                        Some(Err(LookStop::Kept(error))) => return Err(EntryStop::Kept(error)),
                        Some(Err(LookStop::Failed(error, started_on))) => (error, started_on),
                        Some(Ok(Recheck::Changed)) => return Err(EntryStop::Changed),
                        Some(Ok(Recheck::Gone)) => return Ok(Removed::gone(unanswered)),
                        Some(Ok(Recheck::Same)) => {
                            let started_on = StartedOn::now(&[self.volume]);
                            match self.send(path, listed).await {
                                Ok(()) => return Ok(Removed::Deleted),
                                // The look saw it a moment ago, so the delete that took it is the
                                // unanswered one, or someone else's.
                                Err(VolumeError::NotFound(_)) if looks_first => {
                                    return Ok(Removed::gone(unanswered));
                                }
                                Err(error) => {
                                    unanswered |= error.transport_fault().is_some();
                                    (error, started_on)
                                }
                            }
                        }
                    }
                }
            };
            if !looks_first && matches!(error, VolumeError::NotFound(_)) && is_gone(self.volume.as_ref(), path).await {
                return Ok(Removed::AlreadyGone);
            }
            if matches!(error, VolumeError::Cancelled(_)) {
                return self.ended(path, unanswered, EntryStop::Cancelled).await;
            }
            if error.transport_fault().is_some() && holds_back.is_none() {
                holds_back = Some(self.unsettled());
            }
            match self.unless_over(self.wait(&error, &started_on, &budget)).await {
                Some(OutageEnd::Back) => looks_first = true,
                Some(OutageEnd::Cancelled) => return self.ended(path, unanswered, EntryStop::Cancelled).await,
                Some(ended @ (OutageEnd::GaveUp { .. } | OutageEnd::NotWaitable)) => {
                    let lost = lost_connection(ended, &error, &[self.volume]);
                    return Err(EntryStop::Failed { error, lost });
                }
                None if error.transport_fault().is_none() => return Err(EntryStop::Failed { error, lost: None }),
                None => return self.ended(path, unanswered, EntryStop::RunOver).await,
            }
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
        log::warn!(
            target: "delete",
            "{} was sent and never answered, and the delete ended before the server could say whether it went",
            LogPrivate::path(path)
        );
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
        Ok(entry) if entry.size == Some(listed_size) => Ok(Recheck::Same),
        Ok(_) => Ok(Recheck::Changed),
        Err(VolumeError::NotFound(_)) => Ok(Recheck::Gone),
        Err(error) => Err(error),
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
