//! A rest whose start is under way (#261, #1975): claimed by one start, by the id its operation will have. ❗ Each way out
//! settles it under the manager's lock, together with what happens to that operation, and only once:
//!
//! - **`spawn_managed` takes the operation on**: the rest is the operation's.
//! - **A Cancel ends it while it's checked**: the job before it is as it was, at once, whatever the checks still do.
//! - **The start ends any other way** (refused, dropped, a panic): [`ClaimedRest`] gives it back.
//!
//! So ❌ nobody asks afterwards how a start went: by then its operation may have waited, ended, or been canceled.

use std::sync::Arc;

use cmdr_fs::ignore_poison::IgnorePoison;
use cmdr_operation_log::types::OperationId;

use super::{ManagerInner, OperationManager, StartAgain};

/// What a rest that's starting goes on from.
pub(in super::super) struct StartingRest {
    earlier: OperationId,
    /// The press: the new operation's row replaces the kept one's.
    takes_the_row: bool,
    /// The job before it brought something, so files are at the destination.
    brought_anything: bool,
}

/// One start's hold on a rest. Dropped, it gives the rest back, unless its operation has it or a Cancel already did.
pub(crate) struct ClaimedRest {
    manager: Arc<OperationManager>,
    rest: OperationId,
}

impl Drop for ClaimedRest {
    fn drop(&mut self) {
        let gave_back = self.manager.inner.lock_ignore_poison().give_rest_back(&self.rest);
        if gave_back.is_some() {
            // Its row has the Retry again, which the list went without meanwhile.
            self.manager.emit_changed();
        }
    }
}

impl ManagerInner {
    /// Whether `rest` is the id of a start that has a rest, and hasn't used it.
    pub(in super::super) fn is_a_starting_rest(&self, rest: &OperationId) -> bool {
        self.starting_rests.contains_key(rest)
    }

    /// The manager has the operation `rest` now, so nothing offers what it goes on from any more.
    pub(in super::super) fn starting_rest_began(&mut self, rest: &OperationId) {
        if let Some(starting) = self.starting_rests.remove(rest) {
            self.rest_started(&starting.earlier, rest, starting.takes_the_row);
        }
    }

    /// `rest` was canceled while it was being checked. Whether the job before it brought something.
    pub(in super::super) fn starting_rest_canceled(&mut self, rest: &OperationId) -> bool {
        let Some(starting) = self.give_rest_back(rest) else {
            return false;
        };
        let known = self.stopped_moves.take(&starting.earlier);
        self.stopped_moves.stands_again(&starting.earlier, rest, known);
        starting.brought_anything
    }

    fn give_rest_back(&mut self, rest: &OperationId) -> Option<StartingRest> {
        let starting = self.starting_rests.remove(rest)?;
        self.stopped_moves.give_back(&starting.earlier);
        if let Some(kept) = self.kept_mut(&starting.earlier) {
            kept.retrying = false;
        }
        Some(starting)
    }
}

impl OperationManager {
    /// Takes the rest of `earlier`, which `start` goes on with, for the operation `rest`. ❗ Under the caller's lock,
    /// which also saw that it's free.
    pub(super) fn claimed(
        self: &Arc<Self>,
        inner: &mut ManagerInner,
        earlier: &OperationId,
        rest: &OperationId,
        start: &dyn StartAgain,
        takes_the_row: bool,
    ) -> ClaimedRest {
        if let Some(kept) = inner.kept_mut(earlier) {
            kept.retrying = true;
        }
        let starting = StartingRest {
            earlier: earlier.clone(),
            takes_the_row,
            brought_anything: start.brought_anything_before(),
        };
        inner.starting_rests.insert(rest.clone(), starting);
        ClaimedRest {
            manager: Arc::clone(self),
            rest: rest.clone(),
        }
    }

    /// Takes the rest of the stopped `earlier` for the operation `rest`, a start that isn't its button's. `None` when
    /// the button has it, or it started since the caller looked: ❗ one job, started once. `None` as well when a Cancel
    /// ended `rest` meanwhile, which goes on with nothing.
    pub(crate) fn claim_the_rest(
        self: &Arc<Self>,
        earlier: &OperationId,
        rest: &OperationId,
        start: &dyn StartAgain,
    ) -> Option<ClaimedRest> {
        let mut inner = self.inner.lock_ignore_poison();
        let is_free = inner.kept_mut(earlier).is_none_or(|kept| !kept.retrying);
        if !is_free || inner.canceled_starts.contains(rest) || inner.stopped_moves.claim(earlier) != Some(true) {
            return None;
        }
        Some(self.claimed(&mut inner, earlier, rest, start, false))
    }
}
