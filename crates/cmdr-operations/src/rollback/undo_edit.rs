//! [`Operations::undo_edit`](crate::Operations::undo_edit): an edit's undo for a caller that hears how it
//! went. What putting the original back takes: `edited_file.rs`.

use std::sync::Arc;

use cmdr_fs::ignore_poison::IgnorePoison;
use cmdr_operation_log::rollback::{RollbackRefusal, RollbackReport};
#[cfg(doc)]
use cmdr_operation_log::types::SkipReason;
use cmdr_operation_log::types::{Initiator, OperationId};
use tokio::sync::oneshot;

use super::Ends;
use super::edited_file::Landed;
use crate::event_sinks::OperationEventSink;
use crate::save_landed::SaveLanded;
use crate::transfer::original_look::OriginalLook;

/// An edit's undo on its way.
pub struct EditUndo {
    /// The undo's own operation id.
    pub inverse_op_id: OperationId,
    report: oneshot::Receiver<RollbackReport>,
    landed: Landed,
}

/// How an edit's undo ended.
#[derive(Debug, Clone)]
pub struct EditUndone {
    /// What it did with the one file: put back, or left alone and why
    /// ([`SkipReason::Drift`]: it changed, so ask).
    pub report: RollbackReport,
    /// The file as it's there now, when the original went back: what a session that goes on saves
    /// over next.
    pub landed: Option<SaveLanded>,
}

impl EditUndo {
    /// Waits for the undo to end. `None` when it was cut off before it could say how: the app is
    /// quitting.
    pub async fn ended(self) -> Option<EditUndone> {
        let report = self.report.await.ok()?;
        let landed = self.landed.lock_ignore_poison().take();
        Some(EditUndone { report, landed })
    }
}

impl crate::Operations {
    /// Rolls back edit `op_id`, as [`Self::dispatch_rollback`] does, and lets the caller hear how it
    /// went.
    ///
    /// A file that changed since the last save stays, and the report says [`SkipReason::Drift`].
    /// Then show the person the file that's there, and pass the look they were shown as `over`:
    /// their yes replaces THAT file, ❗ and still leaves one that changed again.
    pub fn undo_edit(
        &self,
        op_id: &OperationId,
        initiator: Initiator,
        over: Option<OriginalLook>,
        events: Arc<dyn OperationEventSink>,
    ) -> Result<EditUndo, RollbackRefusal> {
        let (tx, report) = oneshot::channel();
        let landed = Landed::default();
        let ends = Ends {
            report: Some(tx),
            over,
            landed: Arc::clone(&landed),
        };
        let dispatched = self.dispatch_inverse(op_id, initiator, None, events, ends)?;
        Ok(EditUndo {
            inverse_op_id: OperationId::from_wire(dispatched.inverse_op_id),
            report,
            landed,
        })
    }
}
