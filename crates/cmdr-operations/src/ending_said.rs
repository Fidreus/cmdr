//! Whether an operation has said how it ended. An engine says `write-cancelled` where it knows
//! what stayed and what went, and then answers `Cancelled`; a step that only prepares (a scan, a
//! walk, making the folder) answers `Cancelled` bare. Each managed start runs its engine over an
//! [`EndingSaid`] and asks it to say the cancel nobody said, or the dialog waits for good.

use cmdr_operation_log::types::OperationId;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use crate::host::{OperationEventSink, SinkDecorator};
use crate::state::WriteOperationState;
use crate::types::{
    CancelRollback, NotTransferred, WriteCancelledEvent, WriteCompleteEvent, WriteErrorEvent, WriteOperationType,
};

/// Hears an operation's terminal event on its way out, and forwards it: unchanged, but for what
/// [`Self::over_transfer`] and [`Self::over_move`] add to a Cancel.
pub(crate) struct EndingSaid {
    inner: Arc<dyn OperationEventSink>,
    said: AtomicBool,
    /// A copy's or a move's state.
    transfer: Option<Arc<WriteOperationState>>,
    /// How many items a move was to take.
    picked_to_move: Option<usize>,
}

impl EndingSaid {
    /// The sink to run an engine over, and the same one to ask once it's done.
    pub(crate) fn over(inner: Arc<dyn OperationEventSink>) -> (Arc<dyn OperationEventSink>, Arc<Self>) {
        Self::with(inner, None, None)
    }

    /// [`Self::over`] for a copy. ❗ The rest of a stopped one says on any Cancel that it is one: "No files were
    /// copied" hides what the first run brought.
    pub(crate) fn over_transfer(
        inner: Arc<dyn OperationEventSink>,
        state: &Arc<WriteOperationState>,
    ) -> (Arc<dyn OperationEventSink>, Arc<Self>) {
        Self::with(inner, Some(Arc::clone(state)), None)
    }

    /// [`Self::over_transfer`] for a move of `picked` items. ❗ The rest of a stopped one says on any Cancel that copies are
    /// at the destination, also where its engine got to none of them: "Nothing was moved" hides those.
    pub(crate) fn over_move(
        inner: Arc<dyn OperationEventSink>,
        state: &Arc<WriteOperationState>,
        picked: usize,
    ) -> (Arc<dyn OperationEventSink>, Arc<Self>) {
        Self::with(inner, Some(Arc::clone(state)), Some(picked))
    }

    fn with(
        inner: Arc<dyn OperationEventSink>,
        transfer: Option<Arc<WriteOperationState>>,
        picked_to_move: Option<usize>,
    ) -> (Arc<dyn OperationEventSink>, Arc<Self>) {
        let said = AtomicBool::new(false);
        let ending = Arc::new(Self {
            inner,
            said,
            transfer,
            picked_to_move,
        });
        (Arc::clone(&ending) as Arc<dyn OperationEventSink>, ending)
    }

    /// For an engine that answered `Cancelled`: says it, unless the engine did. Nothing had
    /// landed then, since whoever lands or removes anything says its own ending.
    /// `not_transferred` is what a copy or move had left out by then.
    pub(crate) fn say_cancelled(
        &self,
        operation_id: &OperationId,
        operation_type: WriteOperationType,
        not_transferred: Option<NotTransferred>,
    ) {
        if !self.said.load(Ordering::Acquire) {
            SinkDecorator::emit_cancelled(
                self,
                WriteCancelledEvent {
                    operation_id: operation_id.to_string(),
                    operation_type,
                    not_transferred,
                    files_processed: 0,
                    rollback: CancelRollback::none(),
                },
            );
        }
    }
}

impl SinkDecorator for EndingSaid {
    fn inner(&self) -> &dyn OperationEventSink {
        &*self.inner
    }
    fn emit_complete(&self, event: WriteCompleteEvent) {
        self.said.store(true, Ordering::Release);
        self.inner.emit_complete(event);
    }
    fn emit_cancelled(&self, mut event: WriteCancelledEvent) {
        self.said.store(true, Ordering::Release);
        let rollback = &mut event.rollback;
        if let Some(state) = &self.transfer {
            rollback.goes_on = state.is_a_rest();
            if let Some(picked) = self.picked_to_move
                && rollback.took_nothing_back()
                && rollback.originals_still_in_place.is_none()
            {
                rollback.originals_still_in_place = state.originals_from_before(picked);
            }
        }
        self.inner.emit_cancelled(event);
    }
    fn emit_error(&self, event: WriteErrorEvent) {
        self.said.store(true, Ordering::Release);
        self.inner.emit_error(event);
    }
}
