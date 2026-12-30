//! What the deletes of one run on a volume share while a few of them are on their way at once
//! (`DETAILS.md` § "A few files on their way at once"): what may go right now, the one wait for a server
//! that went away, and whether the run is over.
//!
//! ❗ Everything a file is asked before it goes is asked in its own turn, right before its own
//! delete ([`DeleteRun::clear_to_go`]), ❌ never when its turn was handed out: by then the person may
//! have paused, or a neighbor met something.

use std::collections::HashSet;
use std::future::Future;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use cmdr_fs::app_path::{AppPath, AppPathBuf};
use cmdr_fs::volume::{ConnectionState, Volume, VolumeError};
use tokio::sync::{Mutex, watch};
use tokio_util::sync::CancellationToken;

use super::super::state::WriteOperationState;
use super::super::transfer::retry::WaitBudget;
use super::super::transfer::volume::{PathRole, failed_path_text, map_failure_after_wait};
use super::super::transfer::volume_outage::{
    OutageAnnounce, OutageEnd, StartedOn, lost_connection, wait_after_failure, wait_after_failure_announced,
};
use super::super::types::WriteOperationError;
use super::after_a_wait::{FoldersOnTheWay, Waits, WayStop};
use super::entry_stop::EntryStop;
use super::locked_files::first_locked_path;
use crate::removal::deletes_at_once;

pub(super) mod outage;

/// One run of deletes on `volume`.
pub(super) struct DeleteRun<'r> {
    pub(super) volume: &'r Arc<dyn Volume>,
    pub(super) state: &'r Arc<WriteOperationState>,
    announce: Option<OutageAnnounce<'r>>,
    /// What the person picked: the way to one of these is theirs.
    sources: HashSet<AppPathBuf>,
    folders: Mutex<FoldersOnTheWay>,
    waits: Waits,
    /// How many files wait for the server, or are asked about again after it.
    unsettled: watch::Sender<usize>,
    /// Fires once something ended the run: nothing goes any more, sent before or not.
    over: CancellationToken,
    line: Mutex<LastWait>,
    /// [`LastWait::round`], for a reader that isn't in line: how often the connection dropped so far.
    round: AtomicU64,
    /// Whose turn it is to go again, of those a drop cut off (`run/outage.rs`).
    pub(super) goes_again: Mutex<()>,
}

/// How the last wait for a server that went away ended, for those who stood in line behind it.
struct LastWait {
    round: u64,
    ended: OutageEnd,
}

/// Holds back every file that hasn't gone yet, until this one is settled.
pub(super) struct Unsettled<'u>(&'u watch::Sender<usize>);

impl Drop for Unsettled<'_> {
    fn drop(&mut self) {
        self.0.send_modify(|files| *files -= 1);
    }
}

impl<'r> DeleteRun<'r> {
    /// ❗ Before the walk, so a session lost during it counts as a wait too. `announce` hears of each wait:
    /// a delete has no other progress while it stands still.
    pub(super) fn before_the_walk(
        volume: &'r Arc<dyn Volume>,
        state: &'r Arc<WriteOperationState>,
        sources: &[AppPathBuf],
        announce: Option<OutageAnnounce<'r>>,
    ) -> Self {
        let waits = Waits::of(state);
        Self {
            volume,
            state,
            announce,
            sources: sources.iter().cloned().collect(),
            folders: Mutex::new(FoldersOnTheWay::walked(&**volume, &waits)),
            waits,
            unsettled: watch::Sender::new(0),
            over: CancellationToken::new(),
            line: Mutex::new(LastWait {
                round: 0,
                ended: OutageEnd::Back,
            }),
            round: AtomicU64::new(0),
            goes_again: Mutex::new(()),
        }
    }

    /// How many go at once from here on: what the volume takes, and half as many after each drop.
    /// ❗ The server may have hung up for being asked so much at once, and one at a time is what every
    /// server can take.
    pub(super) fn at_once(&self) -> usize {
        let drops = u32::try_from(self.round.load(Ordering::SeqCst)).unwrap_or(u32::MAX);
        deletes_at_once(&**self.volume).checked_shr(drops).unwrap_or(0).max(1)
    }

    /// Nothing goes from here on, and nobody goes on waiting. What was sent still gets its answer.
    pub(super) fn end(&self) {
        self.over.cancel();
    }

    /// Runs `asking`, or answers `None` the moment the run is over. ❌ Never a delete that went out.
    pub(super) async fn unless_over<T>(&self, asking: impl Future<Output = T>) -> Option<T> {
        tokio::select! {
            biased;
            () = self.over.cancelled() => None,
            answer = asking => Some(answer),
        }
    }

    /// Counts a file as waiting for the server until the guard drops.
    pub(super) fn unsettled(&self) -> Unsettled<'_> {
        self.unsettled.send_modify(|files| *files += 1);
        Unsettled(&self.unsettled)
    }

    /// Whether `path` still leads where the walk found it, as far as it has to be asked.
    pub(super) async fn still_leads_to(&self, path: &AppPath) -> Result<(), WayStop> {
        let mut folders = self.folders.lock().await;
        let runtime = self.state.scope().host().runtime();
        folders
            .still_lead_to(&runtime, &**self.volume, &self.sources, &self.waits, path)
            .await
    }

    /// Everything that's asked right before `files` go for the first time: Cancel and Pause, the
    /// folders on their way, and a lock the OS would delete through. ❗ On `Ok`, send them before
    /// anything else is awaited.
    ///
    /// While a file waits for the server, or is asked about again after it, no other one goes: a
    /// delete that takes one file at a time wouldn't have reached it yet either.
    ///
    /// # Errors
    ///
    /// What keeps them. Nothing was sent.
    pub(super) async fn clear_to_go(&self, files: &[&AppPath]) -> Result<(), EntryStop> {
        let asking = async {
            tokio::select! {
                biased;
                // Nothing was sent, so there's no answer to wait for.
                () = self.state.stop_work.cancelled() => Err(EntryStop::Cancelled),
                asked = self.ask_before(files) => asked,
            }
        };
        self.unless_over(asking).await.unwrap_or(Err(EntryStop::RunOver))
    }

    async fn ask_before(&self, files: &[&AppPath]) -> Result<(), EntryStop> {
        let budget = WaitBudget::new();
        // E2E throttle so cancel-during-delete tests on fast virtual MTP have a
        // deterministic window in which to click Cancel before all files are
        // gone. Reuses the copy throttle knob (`set_test_throttle` exposes a
        // generic per-step throttle). Zero-cost outside E2E.
        let mut throttle = self.state.scope().host().pacing().copy_throttle();
        'again: loop {
            if self.state.stop_or_park_async().await {
                return Err(EntryStop::Cancelled);
            }
            if let Some(pause) = throttle.take() {
                crate::rt::time::sleep(pause).await;
            }
            let mut others = self.unsettled.subscribe();
            // The sender lives in `self`, so this can't fail.
            let _ = others.wait_for(|files| *files == 0).await;
            let waits = self.waits.so_far();
            for path in files {
                let started_on = StartedOn::now(&[self.volume]);
                let (folder, error) = match self.still_leads_to(path).await {
                    Ok(()) => continue,
                    Err(WayStop::Changed(error)) => return Err(EntryStop::Kept(error)),
                    Err(WayStop::Unanswered {
                        error: VolumeError::Cancelled(_),
                        ..
                    }) => return Err(EntryStop::Cancelled),
                    Err(WayStop::Unanswered { folder, error }) => (folder, error),
                };
                let _unsettled = self.unsettled();
                match self.wait(&error, &started_on, &budget).await {
                    OutageEnd::Back => continue 'again,
                    OutageEnd::Cancelled => return Err(EntryStop::Cancelled),
                    ended @ (OutageEnd::GaveUp { .. } | OutageEnd::NotWaitable) => {
                        let lost = lost_connection(ended, &error, &[self.volume]);
                        let error = map_failure_after_wait(&folder, PathRole::Source, error, lost);
                        return Err(EntryStop::Kept(error));
                    }
                }
            }
            // A lock the OS would delete through (Windows' read-only file) stops the delete
            // here, as Locked, on every drive the way the local walker stops it on the boot one.
            let paths = files.iter().map(|path| (*path).to_owned());
            if let Some(locked) = first_locked_path(self.volume, self.state, paths).await {
                return Err(EntryStop::Kept(WriteOperationError::FileLocked {
                    path: failed_path_text(&locked),
                }));
            }
            // Asking takes a while, and any of it can have come meanwhile.
            let settled = *others.borrow() == 0 && self.waits.so_far() == waits;
            if settled && !self.state.is_stopping_or_paused() {
                return Ok(());
            }
        }
    }

    /// Waits for the server after `error`, as [`wait_after_failure`] does within this file's own
    /// `budget`, but as one: of all the files a drop cut off, the first in line asks the server to come back,
    /// and the others go by how that ended. ❗ Each asking for itself would be a sign-in each, at a
    /// server that may count them.
    pub(super) async fn wait(&self, error: &VolumeError, started_on: &StartedOn, budget: &WaitBudget) -> OutageEnd {
        if error.transport_fault().is_none() {
            return OutageEnd::NotWaitable;
        }
        let ended = self.wait_in_line(error, started_on, budget).await;
        if ended == OutageEnd::Back {
            self.waits.note_one();
        }
        ended
    }

    async fn wait_in_line(&self, error: &VolumeError, started_on: &StartedOn, budget: &WaitBudget) -> OutageEnd {
        let mut seen = self.round.load(Ordering::SeqCst);
        loop {
            // Nothing to dial: it's back already, or it reads connected and didn't answer.
            if self.volume.connection_state() != Some(ConnectionState::Disconnected) {
                return self.wait_for_server(error, started_on, budget).await;
            }
            let mut last = self.line.lock().await;
            if last.round == seen {
                let ended = self.wait_for_server(error, started_on, budget).await;
                last.round += 1;
                last.ended = ended;
                self.round.store(last.round, Ordering::SeqCst);
                return ended;
            }
            seen = last.round;
            if last.ended != OutageEnd::Back {
                return last.ended;
            }
        }
    }

    async fn wait_for_server(&self, error: &VolumeError, started_on: &StartedOn, budget: &WaitBudget) -> OutageEnd {
        let volumes = [self.volume];
        match &self.announce {
            Some(announce) => {
                wait_after_failure_announced(self.state, error, &volumes, started_on, budget, announce).await
            }
            None => wait_after_failure(self.state, error, &volumes, started_on, budget).await,
        }
    }
}
