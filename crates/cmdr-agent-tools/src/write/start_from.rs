//! What a path write needs beyond the transfer layer's consent rules (`transfer.rs`: `intent_to_run`,
//! `held_to_the_yes`): the undo rule every tool's start applies, and the sources an engine call that
//! binds none is held to.

use cmdr_operations::Reversibility;

use super::intent::ReversibilityView;
use super::transfer_refusal::TransferRefusal;
use crate::ctx::{CallCtx, WriteIntent};
use crate::tool::Failure;

/// Nothing irreversible runs unasked: with a verdict other than `fullyRollbackable` and nobody asked
/// (direct mode), the write refuses `notUndoable`; a person who saw the verdict runs it. Strict: an
/// engine that couldn't say counts too. For a write that has no cheap way back (a rename, a compress).
pub(super) fn require_undoable_or_agreed(call: &CallCtx, intent: &WriteIntent) -> Result<(), Failure<TransferRefusal>> {
    refuse_unasked(call, intent, |verdict| {
        !matches!(verdict, Reversibility::FullyRollbackable)
    })
}

/// [`require_undoable_or_agreed`] for a copy or a move, where a verdict the engine couldn't reach
/// (a flaky share's check timing out) is no reason to refuse: only what it KNOWS undo can't reverse
/// (an archive rewritten, a name overwritten) needs a person's yes.
pub(super) fn refuse_known_irreversible(call: &CallCtx, intent: &WriteIntent) -> Result<(), Failure<TransferRefusal>> {
    refuse_unasked(call, intent, |verdict| matches!(verdict, Reversibility::Not(_)))
}

fn refuse_unasked(
    call: &CallCtx,
    intent: &WriteIntent,
    refuses: impl Fn(Reversibility) -> bool,
) -> Result<(), Failure<TransferRefusal>> {
    match (refuses(intent.reversibility), call.agreed()) {
        (false, _) | (_, Some(_)) => Ok(()),
        (true, None) => Err(Failure::Tool(TransferRefusal::NotUndoable {
            reversibility: ReversibilityView::from(intent.reversibility),
        })),
    }
}

#[cfg(all(test, unix))] // the rig places real temp paths under `/`
mod tests {
    use cmdr_fs::volume::root_volume_id;
    use cmdr_operations::{ConflictResolution, PlannedWrite, ReversibilityUnknown};

    use super::*;
    use crate::test_support::agent_call;
    use crate::write::transfer::tests::{agreed_call, rig};

    /// A write undo can't fully reverse runs only on a person's yes, with the verdict showing.
    #[tokio::test(flavor = "multi_thread")]
    async fn a_write_undo_cant_fully_reverse_needs_a_yes() {
        let rig = rig();
        let engine = rig.host.engine().expect("an engine");
        let mut intent = super::super::intent::plan(
            engine,
            PlannedWrite::Rename { forced: false },
            root_volume_id(),
            Vec::new(),
            Vec::new(),
            None,
            ConflictResolution::Skip,
        )
        .await;
        assert!(require_undoable_or_agreed(&agent_call(), &intent).is_ok());
        for verdict in [
            Reversibility::Unknown(ReversibilityUnknown::CheckFailed),
            Reversibility::Unknown(ReversibilityUnknown::NoTrashHere),
        ] {
            intent.reversibility = verdict;
            let refusal = require_undoable_or_agreed(&agent_call(), &intent).expect_err("nobody agreed");
            assert!(
                matches!(refusal, Failure::Tool(TransferRefusal::NotUndoable { .. })),
                "{verdict:?}"
            );
            assert!(
                require_undoable_or_agreed(&agreed_call(intent.clone()), &intent).is_ok(),
                "a person who saw the verdict said yes"
            );
        }
    }

    /// A copy or a move refuses only what the engine KNOWS can't be undone: a verdict it couldn't reach
    /// (a flaky share's check timing out) doesn't stop a direct-mode copy.
    #[tokio::test(flavor = "multi_thread")]
    async fn a_copy_refuses_a_known_irreversible_verdict_but_not_an_unreachable_one() {
        use cmdr_operation_log::types::NotRollbackableReason;

        let rig = rig();
        let engine = rig.host.engine().expect("an engine");
        let mut intent = super::super::intent::plan(
            engine,
            PlannedWrite::Copy,
            root_volume_id(),
            Vec::new(),
            Vec::new(),
            None,
            ConflictResolution::Skip,
        )
        .await;
        intent.reversibility = Reversibility::Not(NotRollbackableReason::ZipEditUnsupported);
        let refusal = refuse_known_irreversible(&agent_call(), &intent).expect_err("known irreversible");
        assert!(matches!(refusal, Failure::Tool(TransferRefusal::NotUndoable { .. })));
        assert!(refuse_known_irreversible(&agreed_call(intent.clone()), &intent).is_ok());
        intent.reversibility = Reversibility::Unknown(ReversibilityUnknown::CheckTimedOut);
        assert!(refuse_known_irreversible(&agent_call(), &intent).is_ok());
    }
}
