//! A copy or move that has its id and is still being checked: the record its start reserves
//! before the checks that read the whole selection. `spawn_managed` turns it into the real
//! operation, a Cancel ends it at once, and a refusal frees it.
//!
//! It holds no lane, marks no volume busy, and has no state in the registry: all it does is read.
//! `../../DETAILS.md` § "An id before the checks".

use std::sync::Arc;

use cmdr_fs::ignore_poison::IgnorePoison;
use cmdr_fs::volume::VolumeId;
use cmdr_operation_log::types::OperationId;

use super::super::host::OperationEventSink;
use super::super::types::{
    CancelRollback, LifecycleStatus, OriginalsStillInPlace, WriteCancelledEvent, WriteOperationType, WriteSettledEvent,
};
use super::{OpRecord, OperationDescriptor, OperationManager};

/// What a Cancel needs while the operation is still being checked.
pub(super) struct Preparing {
    pub(super) events: Arc<dyn OperationEventSink>,
    pub(super) source_volume_id: VolumeId,
}

/// How far an operation got when its checks ended.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Prepared {
    /// It's the manager's now: it waits, runs, or is over already.
    HandedOver,
    /// A Cancel ended it while it was still being checked. It said so already.
    Canceled,
    /// The checks ended without starting it. ❗ The caller owes [`OperationManager::free_reserved`].
    NotStarted,
}

impl OperationManager {
    /// Puts an operation on the list before its checks, as Running: it's working for the person, and
    /// waits for nobody.
    pub(crate) fn reserve(
        &self,
        descriptor: OperationDescriptor,
        events: Arc<dyn OperationEventSink>,
        source_volume_id: VolumeId,
    ) {
        let operation_id = descriptor.operation_id.clone();
        {
            let mut inner = self.inner.lock_ignore_poison();
            inner.records.insert(
                operation_id.clone(),
                OpRecord {
                    descriptor,
                    status: LifecycleStatus::Running,
                    deferred: None,
                    reserved_lanes: Vec::new(),
                    claimed_preview: None,
                    in_scan_wait: false,
                    preparing: Some(Preparing {
                        events,
                        source_volume_id,
                    }),
                    starts_paused: false,
                    was_reserved: true,
                    retry: None,
                    retry_of: None,
                    before_the_rest: None,
                },
            );
            inner.order.push(operation_id);
        }
        self.emit_changed();
    }

    /// Whether `operation_id` was reserved, and its checks haven't ended, or a rest was claimed for it: the id
    /// the start under way still has to use.
    pub(crate) fn is_reserved(&self, operation_id: &OperationId) -> bool {
        let inner = self.inner.lock_ignore_poison();
        inner.canceled_starts.contains(operation_id)
            || inner.is_a_starting_rest(operation_id)
            || inner
                .records
                .get(operation_id)
                .is_some_and(|record| record.preparing.is_some())
    }

    /// Whether a Cancel ended `operation_id` while it was being checked.
    pub(crate) fn start_was_canceled(&self, operation_id: &OperationId) -> bool {
        self.inner.lock_ignore_poison().canceled_starts.contains(operation_id)
    }

    /// The checks of `operation_id` are over. From here on a Cancel no longer ends it early. Asked once
    /// per reservation.
    pub(crate) fn preparation_ended(&self, operation_id: &OperationId) -> Prepared {
        let mut inner = self.inner.lock_ignore_poison();
        if inner.canceled_starts.remove(operation_id) {
            return Prepared::Canceled;
        }
        let reserved = inner.records.get_mut(operation_id);
        match reserved.and_then(|record| record.preparing.take()) {
            Some(_) => Prepared::NotStarted,
            None => Prepared::HandedOver,
        }
    }

    /// Takes a reserved operation that never started off the list, and lets its dialog's preview go. One
    /// the start claimed meanwhile is `spawn_managed`'s to let go.
    pub(crate) fn free_reserved(&self, operation_id: &OperationId) {
        let preview_id = {
            let mut inner = self.inner.lock_ignore_poison();
            let record = inner.records.get_mut(operation_id);
            record.and_then(|record| record.descriptor.preview_id.take())
        };
        if let Some(preview_id) = preview_id {
            self.previews.let_go(&preview_id);
        }
        self.free_and_remove(operation_id);
        self.emit_changed();
    }

    /// Ends an operation that's still being checked: it says `write-cancelled` and settles now, and
    /// whatever its checks come to starts nothing (`spawn_managed` drops it). `false` when it isn't
    /// being checked (any more).
    ///
    /// ❗ Nothing was touched and nothing journaled, so there's nothing to put back whichever Cancel
    /// it was, and the history never hears of it. The rest of a stopped job goes back to it, in the same moment.
    pub(crate) fn cancel_if_preparing(&self, operation_id: &OperationId) -> bool {
        let (preparing, operation_type, picked, goes_on) = {
            let mut inner = self.inner.lock_ignore_poison();
            let Some(record) = inner.records.get_mut(operation_id) else {
                return false;
            };
            let Some(preparing) = record.preparing.take() else {
                return false;
            };
            let operation_type = record.descriptor.operation_type;
            let picked = record.descriptor.summary.items.as_ref().map_or(1, |items| items.count);
            inner.canceled_starts.insert(operation_id.clone());
            let goes_on = inner.starting_rest_canceled(operation_id);
            (preparing, operation_type, picked, goes_on)
        };
        log::info!(target: "op_manager", "cancel op={operation_id} before it started");
        preparing.events.emit_cancelled(WriteCancelledEvent {
            operation_id: operation_id.to_string(),
            operation_type,
            not_transferred: None,
            files_processed: 0,
            rollback: CancelRollback {
                goes_on,
                // As a rest that ran says it (`ending_said.rs`), but nobody counted the files yet.
                originals_still_in_place: (goes_on && operation_type == WriteOperationType::Move).then_some(
                    OriginalsStillInPlace {
                        count: picked,
                        files: None,
                    },
                ),
                ..CancelRollback::none()
            },
        });
        self.free_reserved(operation_id);
        emit_settled(
            &*preparing.events,
            operation_id,
            operation_type,
            preparing.source_volume_id,
        );
        true
    }

    /// Ends an operation that hasn't run yet, whether it's being checked or waits for its turn. `false`
    /// when it runs, or isn't there.
    ///
    /// ❗ Asked in the order an operation goes through them, so one whose checks end meanwhile is still
    /// caught: asked the other way around, it would wait for its lane only to stop.
    pub(crate) fn cancel_before_it_runs(&self, operation_id: &OperationId) -> bool {
        self.cancel_if_preparing(operation_id) || self.cancel_if_queued(operation_id)
    }

    /// [`Self::cancel_if_preparing`] for every operation still being checked: a quit's stop.
    pub(crate) fn cancel_all_preparing(&self) {
        let ids: Vec<OperationId> = {
            let inner = self.inner.lock_ignore_poison();
            let preparing = inner.records.iter().filter(|(_, record)| record.preparing.is_some());
            preparing.map(|(id, _)| id.clone()).collect()
        };
        for id in ids {
            // allowed-discarded-outcome: one that ended its checks meanwhile is stopped as a running one
            self.cancel_if_preparing(&id);
        }
    }
}

/// `write-settled` of an operation that never started.
pub(crate) fn emit_settled(
    events: &dyn OperationEventSink,
    operation_id: &OperationId,
    operation_type: WriteOperationType,
    source_volume_id: VolumeId,
) {
    events.emit_settled(WriteSettledEvent {
        operation_id: operation_id.to_string(),
        operation_type,
        volume_id: Some(source_volume_id),
        skipped: None,
    });
}
