//! What a path write RUNS from, whichever tool starts it: the rules every start over the transfer
//! layer's consent shares, so no tool restates them.
//!
//! - **What a person agreed to is what runs** ([`intent_to_run`]). With `Consent::Agreed` the start reads
//!   the intent the person was shown and never re-derives it from the request. With nobody asked
//!   (direct mode) it plans from the request. With `NotAsked` (the ask plan saw a miss, so nobody was
//!   asked) it plans too, and refuses `changedWhileAsking` if every end now places: a person was
//!   never shown this.
//! - **A yes covers what the question showed** ([`refuse_unasked_ground`]): protected ground the plan
//!   didn't show (a link swapped in above a profile) is a new question, and with nobody asked there is
//!   no yes.

use std::future::Future;

use cmdr_fs::app_path::AppPathBuf;
use cmdr_operations::{Operations, PlannedWrite, Reversibility};

use super::intent::ReversibilityView;
use super::place::PlacedMiss;
use super::transfer::{Planned, fingerprint};
use super::transfer_refusal::TransferRefusal;
use crate::ctx::{CallCtx, Caution, Consent, WriteIntent};
use crate::tool::Failure;

/// What a start runs from.
pub(super) enum StartFrom {
    /// The intent to run.
    Intent(Box<WriteIntent>),
    /// An end couldn't be placed: an answer, not a failure.
    Miss(Box<PlacedMiss>),
}

/// The intent a start of `kind` runs from: what the person agreed to, else `replan`'s fresh plan
/// (awaited only then). An agreed intent for another kind of write is the host's break.
pub(super) async fn intent_to_run(
    call: &CallCtx,
    kind: PlannedWrite,
    replan: impl Future<Output = Result<Planned, Failure<TransferRefusal>>>,
) -> Result<StartFrom, Failure<TransferRefusal>> {
    match &call.consent {
        // What the person said yes to. ❌ Never re-derived from the request.
        Consent::Agreed(agreed) if agreed.kind == kind => Ok(StartFrom::Intent(agreed.clone())),
        Consent::Agreed(_) => Err(Failure::internal(
            "the question the person answered was about another kind of write",
        )),
        Consent::NobodyToAsk | Consent::NotAsked => match replan.await? {
            // The ask found nothing to ask about (an end it couldn't place), and now every end
            // places: a person was never shown this, so it doesn't run.
            Planned::Ready(_) if matches!(call.consent, Consent::NotAsked) => {
                Err(Failure::Tool(TransferRefusal::ChangedWhileAsking))
            }
            Planned::Ready(intent) => Ok(StartFrom::Intent(intent)),
            Planned::Miss(miss) => Ok(StartFrom::Miss(miss)),
        },
    }
}

/// The yes covers the cautions the question showed, no more: `fresh` is what the start finds NOW.
/// Ground that appeared since (a link swapped in above a profile) is a new question, and with
/// nobody asked there is no yes. Both are `needsPerson`, listing what's shown and what's new.
pub(super) fn refuse_unasked_ground(
    call: &CallCtx,
    shown: &[Caution],
    fresh: Vec<Caution>,
) -> Result<(), Failure<TransferRefusal>> {
    let new_ground = fresh.iter().any(|caution| !shown.contains(caution));
    if !new_ground && (shown.is_empty() || call.agreed().is_some()) {
        return Ok(());
    }
    let mut cautions = fresh;
    for caution in shown {
        if !cautions.contains(caution) {
            cautions.push(caution.clone());
        }
    }
    Err(Failure::Tool(TransferRefusal::NeedsPerson { cautions }))
}

/// What a write that must stay undoable needs before it runs: either undo covers all of it, or a
/// person agreed knowingly with the verdict showing. ❌ Never `FullyRollbackable` assumed: an
/// edit inside an archive, or a verdict the engine couldn't reach, runs only on a yes.
pub(super) fn require_undoable_or_agreed(call: &CallCtx, intent: &WriteIntent) -> Result<(), Failure<TransferRefusal>> {
    match (intent.reversibility, call.agreed()) {
        (Reversibility::FullyRollbackable, _) | (_, Some(_)) => Ok(()),
        (verdict, None) => Err(Failure::Tool(TransferRefusal::NotUndoable {
            reversibility: ReversibilityView::from(verdict),
        })),
    }
}

/// Every source is still what the plan read (and what a person said yes to), for a start whose
/// engine call binds no sources of its own. A source gone or unreadable refuses
/// `sourceUnavailable`, one that changed refuses `sourceChanged`. The first changed one, in the
/// intent's order, is named.
pub(super) async fn hold_sources(
    engine: &Operations,
    intent: &WriteIntent,
    paths: &[AppPathBuf],
) -> Result<(), Failure<TransferRefusal>> {
    let Some(expected) = &intent.expected_sources else {
        return Err(Failure::internal("the write's intent lacks its sources' fingerprints"));
    };
    let now = fingerprint(engine, &intent.volume_id, paths, &intent.sources).await?;
    if now == *expected {
        return Ok(());
    }
    let changed = intent
        .sources
        .iter()
        .zip(paths)
        .find(|(_, path)| now.fingerprint_of(path) != expected.fingerprint_of(path))
        .map_or_else(|| intent.sources[0].path.clone(), |(place, _)| place.path.clone());
    Err(Failure::Tool(TransferRefusal::SourceChanged { path: changed }))
}

#[cfg(all(test, unix))] // the rig places real temp paths under `/`
mod tests {
    use cmdr_operations::{ConflictResolution, ReversibilityUnknown};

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
            "root".into(),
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
}
