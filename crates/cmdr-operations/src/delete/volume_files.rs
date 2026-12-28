//! The files of a volume delete, a few on their way at once so the round trips to a server overlap:
//! as many as the volume takes (`Volume::max_concurrent_deletes`), the next one as soon as any has
//! answered. A backend that batches (`Volume::delete_batch_size`) sends one batch at a time.
//! `DETAILS.md` § "A few files on their way at once".
//!
//! ❗ Once something ends the run, nothing more goes, and it still ends only when every delete that
//! went out has answered: each that went is counted and in the history, whatever ended the run.

use std::collections::BTreeMap;

use cmdr_fs::app_path::AppPath;
use cmdr_fs::log_private::LogPrivate;
use cmdr_fs::volume::{VolumeError, VolumeId};
use cmdr_operation_log::types::OperationId;

use super::super::endings::ItemEnding;
use super::super::event_sinks::OperationEventSink;
use super::super::state::WriteOperationState;
use super::super::transfer::volume::label_of;
use super::super::transfer::volume_outage::StartedOn;
use super::super::types::{WriteOperationError, WriteOperationPhase, WriteOperationType, WriteProgressEvent};
use super::completed::emit_stopped;
use super::entry_stop::EntryStop;
use super::run::DeleteRun;
use super::run::outage::{Removed, Start};
use super::source_countdown::SourceCountdown;
use super::volume_scan::VolumeDeleteEntry;
use crate::removal::{Window, earns_a_turn_alone, may_be_a_busy_neighbor};

/// The file part of one volume delete.
pub(super) struct FileDeletes<'r> {
    pub(super) run: &'r DeleteRun<'r>,
    pub(super) volume_id: &'r VolumeId,
    pub(super) events: &'r dyn OperationEventSink,
    pub(super) operation_id: &'r OperationId,
    pub(super) countdown: &'r mut SourceCountdown,
    pub(super) files_total: usize,
    pub(super) bytes_total: u64,
    pub(super) files_done: usize,
    pub(super) bytes_done: u64,
    pub(super) last_progress: crate::rt::Instant,
}

/// Which turn of a request this is.
enum TurnOf {
    First,
    /// The server refused the first one with this, busy with a neighbor, so nothing is beside this one.
    Alone(VolumeError),
}

/// What came of one request: a file's delete, or a batch's.
struct RequestEnd {
    /// Its place in the walk's order.
    place: usize,
    was_alone: bool,
    /// One per file, in order.
    ends: Vec<Result<Removed, EntryStop>>,
}

/// Why no further file goes.
// DEFAULT-OK: nothing has ended the run yet
#[derive(Default)]
struct RunEnd {
    cancelled: bool,
    /// The failure to report, with its file's place in the walk's order. ❗ The first in THAT order,
    /// ❌ not the first to arrive, so the same failures always name the same file.
    failure: Option<(usize, WriteOperationError)>,
}

impl RunEnd {
    fn has_come(&self) -> bool {
        self.cancelled || self.failure.is_some()
    }
}

impl FileDeletes<'_> {
    /// Deletes `files`, in the walk's order.
    ///
    /// # Errors
    ///
    /// A Cancel, already announced, or the first file's failure, against its own path. A Cancel
    /// that any file met wins over a failure: the person knows why it stopped.
    pub(super) async fn delete(mut self, files: &[&VolumeDeleteEntry]) -> Result<(), WriteOperationError> {
        let run = self.run;
        let volume = &**run.volume;
        // An object store takes a batch by key with no per-file stat: these are files the scan just listed.
        let batch = volume.delete_batch_size().map_or(1, std::num::NonZeroUsize::get);
        let requests = files.len().div_ceil(batch);
        let files_of = |place: usize| &files[place * batch..files.len().min((place + 1) * batch)];
        let mut window = Window::new();
        let mut next = 0;
        let mut busy: BTreeMap<usize, VolumeError> = BTreeMap::new();
        let mut one_goes_alone = false;
        let mut end = RunEnd::default();
        loop {
            if !end.has_come() && !one_goes_alone {
                if busy.is_empty() {
                    while next < requests && window.len() < run.at_once() {
                        window.send(take(run, next, files_of(next), TurnOf::First));
                        next += 1;
                    }
                } else if window.len() == 0
                    && let Some((place, refusal)) = busy.pop_first()
                {
                    window.send(take(run, place, files_of(place), TurnOf::Alone(refusal)));
                    one_goes_alone = true;
                }
            }
            let Some(answered) = window.next().await else { break };
            let RequestEnd { place, was_alone, ends } = answered.answer;
            if was_alone {
                one_goes_alone = false;
            }
            let earns_another = !was_alone && earns_a_turn_alone(volume, 1 + usize::from(answered.had_company));
            for (at, (entry, ended)) in files_of(place).iter().zip(ends).enumerate() {
                match ended {
                    Ok(removed) => self.count(entry, removed),
                    Err(EntryStop::Cancelled) => end.cancelled = true,
                    Err(EntryStop::RunOver) => {}
                    Err(EntryStop::Failed { error, lost: None }) if earns_another && may_be_a_busy_neighbor(&error) => {
                        busy.insert(place, error);
                    }
                    Err(stop) => {
                        let place = place * batch + at;
                        if end.failure.as_ref().is_none_or(|(first, _)| place < *first) {
                            end.failure = Some((place, stop.into_error(&entry.path, volume)));
                        }
                    }
                }
            }
            if end.has_come() {
                run.end();
            } else if let Some(entry) = files_of(place).last() {
                self.say_how_far(entry);
            }
        }
        if end.cancelled {
            return Err(emit_stopped(
                self.events,
                run.state,
                self.operation_id,
                WriteOperationType::Delete,
                None,
            ));
        }
        end.failure.map_or(Ok(()), |(_, failure)| Err(failure))
    }

    /// Counts one file that's gone, and journals it when this run removed it.
    fn count(&mut self, entry: &VolumeDeleteEntry, removed: Removed) {
        match removed {
            Removed::Deleted => record_deleted_leaf(self.run.state, self.volume_id, entry),
            // Gone between the scan and its delete: its absence is what this
            // delete is for, so it counts as done (`already_gone.rs`), with no
            // journal row: we removed nothing.
            Removed::AlreadyGone => log::info!(
                target: "already_gone",
                "op={}: {} vanished before its delete; counting it as done",
                self.operation_id,
                LogPrivate::path(&entry.path)
            ),
        }
        self.files_done += 1;
        // `progress_bytes` (not `size`) so the numerator stays in lockstep
        // with the dedup'd `total_bytes` denominator. See
        // `VolumeDeleteEntry::progress_bytes` for the contract.
        let bytes = entry.progress_bytes;
        self.bytes_done += bytes;
        self.run.state.settle(ItemEnding::Removed { bytes }, 1);
        self.countdown
            .entry_done(self.events, self.operation_id, &entry.path, true);
    }

    fn say_how_far(&mut self, entry: &VolumeDeleteEntry) {
        let state = self.run.state;
        if crate::rt::since(self.last_progress) < state.progress_interval {
            return;
        }
        let current_file = label_of(&entry.path);
        state.emit_progress_via_sink(
            self.events,
            WriteProgressEvent::new(
                self.operation_id,
                WriteOperationType::Delete,
                WriteOperationPhase::Deleting,
                current_file.clone(),
                self.files_done,
                self.files_total,
                self.bytes_done,
                self.bytes_total,
            ),
        );
        state.scope().status().update(
            self.operation_id,
            WriteOperationPhase::Deleting,
            current_file,
            self.files_done,
            self.files_total,
            self.bytes_done,
            self.bytes_total,
        );
        self.last_progress = crate::rt::now();
    }
}

/// Asks what has to be asked about `files`, then sends their one request and sees it through.
async fn take(run: &DeleteRun<'_>, place: usize, files: &[&VolumeDeleteEntry], turn: TurnOf) -> RequestEnd {
    let paths: Vec<&AppPath> = files.iter().map(|entry| &*entry.path).collect();
    let was_alone = matches!(turn, TurnOf::Alone(_));
    let ends = match (run.clear_to_go(&paths).await, files) {
        // The first says why. The rest of its batch wasn't sent either.
        (Err(stop), _) => vec![Err(stop)],
        (Ok(()), [entry]) if run.volume.delete_batch_size().is_none() => {
            let start = match turn {
                TurnOf::First => Start::Now,
                TurnOf::Alone(refusal) => Start::AskAgain(refusal),
            };
            vec![run.delete_entry(&entry.path, entry.listed, start).await]
        }
        (Ok(()), batch) => delete_batch(run, batch).await,
    };
    RequestEnd { place, was_alone, ends }
}

/// Deletes `batch` in one `delete_files` call, then takes each file the call
/// couldn't delete into its own outage loop (`DeleteRun::delete_entry`), starting
/// at the wait: a file the drop cut off is re-checked and deleted once the
/// share is back. After the first failure for good, the rest keep the batch's
/// own answer: the delete ends there anyway.
async fn delete_batch(run: &DeleteRun<'_>, batch: &[&VolumeDeleteEntry]) -> Vec<Result<Removed, EntryStop>> {
    let paths: Vec<_> = batch.iter().map(|entry| entry.path.clone()).collect();
    let started_on = StartedOn::now(&[run.volume]);
    let Some(answers) = run.answer_in_time(run.volume.delete_files(&paths)).await else {
        return batch.iter().map(|_| still_out(run)).collect();
    };
    let mut results = Vec::with_capacity(batch.len());
    let mut stopped = false;
    for (entry, answer) in batch.iter().zip(answers) {
        let result = match answer {
            Ok(()) => Ok(Removed::Deleted),
            Err(error) if stopped => Err(EntryStop::Failed { error, lost: None }),
            Err(error) => {
                let start = Start::Answered(error, started_on.clone());
                run.delete_entry(&entry.path, entry.listed, start).await
            }
        };
        stopped |= result.is_err();
        results.push(result);
    }
    results
}

/// One file of a batch that the server never answered for.
fn still_out(run: &DeleteRun<'_>) -> Result<Removed, EntryStop> {
    run.state.endings.delete_unanswered();
    Err(EntryStop::Cancelled)
}

/// Journals a deleted leaf under the REAL volume id so "when did I delete
/// dog.jpg" is searchable for SMB / MTP too. Delete is never rollbackable (the
/// op finalizes `permanent_delete`), so these rows exist purely for search —
/// one per leaf, deliberately.
fn record_deleted_leaf(state: &std::sync::Arc<WriteOperationState>, volume_id: &VolumeId, entry: &VolumeDeleteEntry) {
    super::super::journal::record_volume_leaf(
        state.scope(),
        cmdr_operation_log::types::EntryType::File,
        volume_id,
        &entry.path,
        None,
        Some(entry.progress_bytes as i64),
        None,
        false,
        cmdr_operation_log::types::ItemOutcome::Done,
    );
}
