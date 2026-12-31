//! The queue window's Retry on a "Couldn't finish" row: how a retained failure
//! keeps a way to start again, and the one call that does it.
//!
//! The manager holds the recipe as a [`StartAgain`] trait object, never as the
//! routing type that implements it (`routing/retry.rs`): the recipe re-enters
//! routing, routing starts operations through the manager, and a manager that
//! named the routing type would weld the two into one module cycle.

use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;

use super::super::Operations;
use super::super::types::{LifecycleStatus, RetryOf, RetryOutcome, WriteOperationError, WriteOperationStartResult};
use crate::brought_before::is_a_missing_right;
use crate::host::EngineHost;
use crate::stayed::WhatStayed;

pub(super) mod never_began;
pub(super) mod starting;
pub(super) mod stopped_moves;
use stopped_moves::StoppedMove;

use super::{ManagerInner, OperationManager, OperationSnapshot};
use cmdr_fs::ignore_poison::IgnorePoison;
use cmdr_operation_log::types::OperationId;

/// Starts a failed operation again, as a NEW operation. Implemented by the
/// routing that started the original (`routing/retry.rs`), which says what
/// carries over and what resets.
pub(crate) trait StartAgain: Send + Sync {
    /// Starts it on `engine`, the engine whose queue holds the failed row.
    fn start_again<'a>(
        &'a self,
        engine: &'a Operations,
    ) -> Pin<Box<dyn Future<Output = Result<WriteOperationStartResult, WriteOperationError>> + Send + 'a>>;

    /// The start of just what `stayed` behind, for an operation that did the rest. `None` where no
    /// start does all of that.
    fn of_what_stayed(&self, stayed: &WhatStayed) -> Option<Arc<dyn StartAgain>>;

    /// The whole start again, for an operation that failed, kept from replacing what that one landed.
    /// `None` where this start as it is never would, and there is nothing it could leave alone.
    fn sparing_what_landed(&self, stayed: &WhatStayed) -> Option<Arc<dyn StartAgain>>;

    /// What [`Self::sparing_what_landed`] goes by, for a move asked for again without its row
    /// (`retry/stopped_moves.rs`). `None` for a start nobody asks for that way.
    fn stopped_with(&self, _stayed: &WhatStayed) -> Option<StoppedMove> {
        None
    }

    /// What this start goes on from, when it's itself the rest of a stopped job. For one that stopped before it
    /// did anything: what was there before is there still. `None` for any other start.
    fn goes_on_from(&self) -> Option<StoppedMove> {
        None
    }

    /// Whether a job before this start brought something, which is at the destination.
    fn brought_anything_before(&self) -> bool {
        false
    }

    /// Whether an agent started the job this one goes back to, however often a person retried it.
    fn is_an_agents(&self) -> bool {
        false
    }

    /// Whether the volumes that served it still do. ❗ A drive that was pulled out and came back may have lost
    /// what it had only in its cache. It asks the host, so ❌ not under the manager's lock.
    fn is_served_as_before(&self, _host: &EngineHost) -> bool {
        true
    }
}

/// How an operation that ended as `status` starts again, from its own start. ❗ A partly done one takes only
/// what stayed behind: the whole would transfer again what landed.
///
/// It goes through everything the operation landed, so ask it off the manager's lock, all but for a start
/// attached in the moment between two looks.
///
/// `lacked_a_right`: a missing right stopped it. ❗ An agent's job offers nobody its rest then, since what's off
/// limits is for the person to decide.
pub(super) fn starts_again(
    status: LifecycleStatus,
    lacked_a_right: bool,
    stayed: Option<&WhatStayed>,
    start: Arc<dyn StartAgain>,
) -> Option<Arc<dyn StartAgain>> {
    match status {
        _ if lacked_a_right && start.is_an_agents() => None,
        LifecycleStatus::PartlyDone => stayed.and_then(|stayed| start.of_what_stayed(stayed)),
        _ => Some(
            stayed
                .and_then(|stayed| start.sparing_what_landed(stayed))
                .unwrap_or(start),
        ),
    }
}

/// One retained failure: the row the queue window shows, and how to start the
/// operation again when the person asks.
#[derive(Clone)]
pub(crate) struct RetainedFailure {
    pub(super) snapshot: OperationSnapshot,
    /// What it left behind and what it landed, while its start hasn't said how it starts again.
    stayed: Option<WhatStayed>,
    retry: Option<Arc<dyn StartAgain>>,
    /// A Retry for this row is starting right now. A second click in that
    /// window must not start a second copy of the same transfer.
    retrying: bool,
    /// Its Retry is there only while the volumes that served it are: after a Cancel, and after a missing right.
    tied_to_its_drives: bool,
}

impl RetainedFailure {
    pub(super) fn new(
        snapshot: OperationSnapshot,
        stayed: Option<WhatStayed>,
        retry: Option<Arc<dyn StartAgain>>,
    ) -> Self {
        Self {
            stayed: stayed.filter(|_| retry.is_none()),
            tied_to_its_drives: snapshot.error.as_ref().is_some_and(is_a_missing_right),
            snapshot,
            retry,
            retrying: false,
        }
    }

    /// A canceled operation's, whose `rest` its dialog offers. ❌ Not one of the queue's rows.
    pub(super) fn canceled(snapshot: OperationSnapshot, rest: Arc<dyn StartAgain>) -> Self {
        Self {
            tied_to_its_drives: true,
            ..Self::new(snapshot, None, Some(rest))
        }
    }

    /// How it starts again, where that counts only while its volumes are the same: for a look off the lock.
    pub(super) fn needs_its_drives(&self) -> Option<Arc<dyn StartAgain>> {
        self.retry.clone().filter(|_| self.tied_to_its_drives)
    }

    /// The row as the snapshot carries it.
    pub(super) fn row(&self) -> OperationSnapshot {
        OperationSnapshot {
            can_retry: self.retry.is_some() && !self.retrying,
            ..self.snapshot.clone()
        }
    }
}

/// The job a Retry of `row` takes the rest of, so its own ending can say how much of the whole is there.
/// `None` for a stopped one: its Retry is the whole start again, and counts everything itself.
fn first_job_of(row: &OperationSnapshot) -> Option<RetryOf> {
    let list = row.not_transferred.as_ref()?;
    let tally = list.tally.filter(|_| row.status == LifecycleStatus::PartlyDone)?;
    Some(match list.retry_of {
        Some(first) => RetryOf {
            done: first.done + tally.done,
            ..first
        },
        None => RetryOf {
            total: tally.total,
            done: tally.done,
        },
    })
}

impl ManagerInner {
    /// The kept row of `operation_id`, or what its Cancel keeps out of the queue.
    fn kept_mut(&mut self, operation_id: &OperationId) -> Option<&mut RetainedFailure> {
        let is_it = |failure: &RetainedFailure| failure.snapshot.operation_id == operation_id.as_str();
        match self.failures.iter().position(is_it) {
            Some(at) => self.failures.get_mut(at),
            None => self.stopped_moves.canceled_mut(operation_id),
        }
    }
}

impl OperationManager {
    /// Gives `operation_id` a way to start again if it fails. Called by the
    /// routing that started it, right after the start returned the id.
    ///
    /// The operation may have run and failed in the moment between the two (a
    /// destination refusing its first write), so a retained failure takes the
    /// recipe too, and the queue re-broadcasts so its row grows the Retry.
    pub(crate) fn attach_retry(&self, operation_id: &OperationId, retry: Arc<dyn StartAgain>) {
        let is_it = |failure: &RetainedFailure| failure.snapshot.operation_id == operation_id.as_str();
        let (status, lacked_a_right, stayed) = {
            let mut inner = self.inner.lock_ignore_poison();
            if let Some(record) = inner.records.get_mut(operation_id) {
                record.retry = Some(Arc::clone(&retry));
            }
            match inner.failures.iter_mut().find(|failure| is_it(failure)) {
                Some(failure) if failure.retry.is_none() => (
                    failure.snapshot.status,
                    failure.snapshot.error.as_ref().is_some_and(is_a_missing_right),
                    failure.stayed.take(),
                ),
                _ => return,
            }
        };
        let Some(retry) = starts_again(status, lacked_a_right, stayed.as_ref(), retry) else {
            return;
        };
        let failure_changed = {
            let mut inner = self.inner.lock_ignore_poison();
            let failure = inner.failures.iter_mut().find(|failure| is_it(failure));
            failure.is_some_and(|failure| failure.retry.replace(retry).is_none())
        };
        if failure_changed {
            self.emit_changed();
        }
    }

    /// Starts a retained failure again, or the rest of a canceled operation. On a start, the failed row is gone (the
    /// new operation's row replaces it); on a refusal, it stays, with its Retry,
    /// and the refusal goes back to the caller.
    pub(super) async fn retry_failure(
        self: &Arc<Self>,
        engine: &Operations,
        asked: &OperationId,
    ) -> Result<RetryOutcome, WriteOperationError> {
        // A rest that never began has its button from the job before it.
        let operation_id = &self.inner.lock_ignore_poison().stopped_moves.stands_for(asked);
        // ❗ Its id from the claim on, so whatever ends the start finds the rest by it (`starting.rs`).
        let rest = cmdr_operation_log::new_operation_id();
        let (retry, first, tied, claimed) = {
            let mut inner = self.inner.lock_ignore_poison();
            let Some(failure) = inner.kept_mut(operation_id) else {
                return Ok(RetryOutcome::NothingToRetry);
            };
            let (retry, first, tied) = match (&failure.retry, failure.retrying) {
                (Some(retry), false) => (
                    Arc::clone(retry),
                    first_job_of(&failure.snapshot),
                    failure.tied_to_its_drives,
                ),
                _ => return Ok(RetryOutcome::NothingToRetry),
            };
            // The clipboard goes by this one. A copy's stop has none, and a move's may be forgotten.
            let _ = inner.stopped_moves.claim(operation_id);
            let claimed = self.claimed(&mut inner, operation_id, &rest, &*retry, true);
            (retry, first, tied, claimed)
        };
        if tied && !retry.is_served_as_before(&self.host) {
            log::info!(target: "op_manager", "no retry of op={operation_id}: a volume it used went away since");
            // Its row says so with the broadcast this makes.
            drop(claimed);
            return Ok(RetryOutcome::NothingToRetry);
        }
        log::info!(target: "op_manager", "retry failed op={operation_id}");
        let started = retry.start_again(&engine.speaking_for(rest.clone())).await;
        drop(claimed);
        let result = started?;
        // One canceled before it began has no history, and nothing of its own to tell.
        if !self.inner.lock_ignore_poison().stopped_moves.never_began(&rest) {
            if let Some(first) = first {
                self.note_retry_of(&rest, first);
            }
            if let Some(writer) = engine.operation_log().writer() {
                writer.note_retried(operation_id, &rest);
            }
        }
        Ok(RetryOutcome::Started {
            operation_id: result.operation_id,
        })
    }
}

impl Operations {
    /// Starts a failed operation again from its queue row. Backs the
    /// `retry_failed_operation` IPC command.
    ///
    /// Also the rest of a canceled copy or move, which has no row ([`Self::kept_operation`]).
    ///
    /// [`RetryOutcome::NothingToRetry`] for an id with no retained failure, one
    /// with no way to start again, or one already starting; a refused start (a
    /// volume that is gone) comes back as the typed error and leaves the row as it
    /// was.
    pub async fn retry_failed_operation(
        &self,
        operation_id: &OperationId,
    ) -> Result<RetryOutcome, WriteOperationError> {
        self.manager().retry_failure(self, operation_id).await
    }
}
