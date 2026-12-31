//! What happens to an operation on its way or after it: a pause, a cancel, a rollback, an undo. Each at a
//! place the cell knows (`door.rs`), and what each owes afterwards.

use std::sync::Arc;

use cmdr_fs::ignore_poison::IgnorePoison;
use cmdr_operation_log::types::{Initiator, RollbackState};
use cmdr_operations::testing::{
    CancelRollbackOutcome, CollectorEventSink, RollbackSupport, TestOperationLog, times_parked,
};
use cmdr_operations::{OperationEventSink, Operations, PauseOutcome, SourceItemOutcome, WriteOperationPhase};

use super::super::suite_host::engine_journaling_into;
use super::DriveType;
use super::cell::{CELL_LIMIT, PairOp, Progress, Started};
use super::door::Door;
use super::tree::{self, FROM, TO, Tree};

/// What a cell's folder holds after an operation: the lines of the source folder, and all the others.
pub(super) struct Sides {
    pub(super) left: Vec<String>,
    pub(super) arrived: Vec<String>,
}

/// What the engine says of rolling back `op` from `from` to `to` on its way, and why that's not on offer
/// when it isn't. The app then offers Cancel alone.
pub(super) fn rollback_of(op: PairOp, from: DriveType, to: DriveType) -> (RollbackSupport, Option<&'static str>) {
    match op {
        PairOp::Copy | PairOp::Compress => (RollbackSupport::Supported, None),
        PairOp::Move if from != to => (
            RollbackSupport::CrossVolumeMove,
            Some("each original goes once its copy is there, so there's nothing left to give a landed file back to"),
        ),
        PairOp::Move if from == DriveType::Local => (RollbackSupport::Supported, None),
        PairOp::Move => (
            RollbackSupport::SameVolumeMove,
            Some("the drive renames each item itself, and a stopped move sends none of them back"),
        ),
    }
}

/// Shown with `--no-capture`: where the app offers no Rollback, and why.
#[test]
#[allow(clippy::print_stdout, reason = "the list is what a person runs this for")]
fn what_cant_be_rolled_back_has_a_reason() {
    for from in DriveType::ALL {
        for to in DriveType::ALL {
            let (support, why) = rollback_of(PairOp::Move, *from, *to);
            assert_eq!(
                support == RollbackSupport::Supported,
                why.is_none(),
                "Move from {from:?} to {to:?} says why, or can be rolled back"
            );
            if let Some(why) = why {
                println!("no rollback, so its cell ends as a cancel: Move from {from:?} to {to:?}: {why}");
            }
        }
    }
}

/// A cancel or a rollback of an operation on its way.
pub(super) struct Stop {
    pub(super) op: PairOp,
    pub(super) roll_back: bool,
    /// What [`rollback_of`] says of it.
    pub(super) support: RollbackSupport,
    /// Whether it asks a volume for its bytes, so a small file lands while the big one is held.
    pub(super) lands_a_file_first: bool,
}

/// How a stopped operation ended, by its own word.
pub(super) struct Stopped {
    rolled_back: bool,
    /// Files it says it was done with.
    files: usize,
    /// Files it had said were done when the stop came.
    landed_before: usize,
    /// The picked items it says it was done with.
    items: Vec<ItemDone>,
}

/// A picked item, as the operation's last word on it has it.
struct ItemDone {
    name: &'static str,
    /// Whether it says that the original is gone.
    source_removed: bool,
}

/// The picked items `events` calls done.
fn items_done(events: &CollectorEventSink) -> Vec<ItemDone> {
    let said = events.source_items_done.lock_ignore_poison();
    let last_word = |name: &str| {
        let where_it_was = format!("{FROM}/{name}");
        said.iter().rfind(|item| item.source_path.ends_with(&where_it_was))
    };
    tree::PICKED
        .into_iter()
        .filter_map(|name| {
            let item = last_word(name).filter(|item| item.outcome == SourceItemOutcome::Done)?;
            Some(ItemDone {
                name,
                source_removed: item.source_removed,
            })
        })
        .collect()
}

impl Started {
    /// Waits until it stands at `door`. A cell that comes too late has shown nothing, so that's a failure.
    async fn is_held(&self, door: &Door) {
        cmdr_fs::testing::wait_until_async(CELL_LIMIT, "the operation to reach the middle", || {
            door.reached() || self.is_over()
        })
        .await;
        assert!(door.reached(), "it was already done: nothing held it on the way");
        assert!(!self.is_over(), "it was already done when the stop came");
    }

    /// Pauses it where `door` holds it, and lets it go on once it really stood still.
    pub(super) async fn pause_and_go_on(&self, engine: &Operations, door: &Door, op: PairOp, progress: &Progress) {
        progress.now("waiting for the middle of the big file");
        self.is_held(door).await;

        progress.now("waiting for the pause to be kept");
        assert_eq!(
            engine.pause_operation(&self.id),
            PauseOutcome::Applied,
            "it can be paused"
        );
        door.set_paused(true);
        door.open();
        // The count says that it stands still; the flag alone only says that somebody asked.
        cmdr_fs::testing::wait_until_async(CELL_LIMIT, "the operation to stand still", || {
            self.is_over() || times_parked(engine, &self.id).is_none_or(|times| times > 0)
        })
        .await;
        assert!(!self.is_over(), "it ran on to its end through the pause");
        // A compress reads ahead of what it packs, by as much as it has room for.
        if op != PairOp::Compress {
            assert_eq!(
                door.read_while_paused(),
                0,
                "reads of the big file begun during the pause"
            );
        }
        door.set_paused(false);
        assert_eq!(engine.resume_operation(&self.id), PauseOutcome::Applied, "it can go on");
        progress.now("running the rest of the operation");
    }

    /// The most files a copy or move has said were done.
    fn landed_so_far(&self) -> usize {
        let told = self.events.progress.lock_ignore_poison();
        let copying = told
            .iter()
            .filter(|event| matches!(event.phase, WriteOperationPhase::Copying));
        copying.map(|event| event.files_done).max().unwrap_or(0)
    }

    /// Stops it where `door` holds it, and waits until it's over.
    pub(super) async fn stop_at(&self, engine: &Operations, door: &Door, stop: Stop, progress: &Progress) -> Stopped {
        progress.now("waiting for the middle of the big file");
        self.is_held(door).await;
        // Without one there, a stop that takes back what had landed would look like one that keeps it.
        if stop.lands_a_file_first && !door.is_before_a_rename() {
            progress.now("waiting for a small file to land beside the big one");
            cmdr_fs::testing::wait_until_async(CELL_LIMIT, "a small file to land", || {
                self.landed_so_far() > 0 || self.is_over()
            })
            .await;
        }
        let landed_before = self.landed_so_far();

        progress.now("stopping the operation");
        let id = self.id.to_string();
        let row = engine.list_operations().into_iter().find(|row| row.operation_id == id);
        let support = row.expect("a running operation is on the list").rollback_support;
        assert_eq!(support, stop.support, "what the engine says of rolling it back");
        engine.cancel_write_operation(&self.id, stop.roll_back);
        door.open();
        self.is_over_cleanly().await;
        // A WebDAV server can still finish an upload that was dropped, so the engine asks for its working
        // file once more after the operation is over (`network_transfer_test_support.rs`).
        engine.leftover_cleanups_settled().await;

        assert!(
            self.events.complete.lock_ignore_poison().is_empty(),
            "it was already done: the stop changed nothing"
        );
        let cancelled = self.events.cancelled.lock_ignore_poison();
        let [cancelled] = &cancelled[..] else {
            panic!("it says once that it was stopped: {cancelled:?}");
        };
        // A compress is stopped before its archive exists, so there's nothing it takes back.
        let rolled_back = stop.roll_back && support == RollbackSupport::Supported && stop.op != PairOp::Compress;
        let outcome = if rolled_back {
            CancelRollbackOutcome::RolledBack
        } else {
            CancelRollbackOutcome::NotRolledBack
        };
        // Where the engine says it can't put things back, the app offers no Rollback, and one that comes
        // all the same has to end as a cancel.
        assert_eq!(
            cancelled.rollback.outcome, outcome,
            "what it says about a rollback, with {support:?}"
        );
        Stopped {
            rolled_back,
            files: cancelled.files_processed,
            landed_before,
            items: items_done(&self.events),
        }
    }
}

/// What a stopped `op` owes both sides.
#[track_caller]
pub(super) fn after_a_stop(stop: &Stopped, op: PairOp, carried: Tree, sides: &Sides) {
    let Sides { left, arrived } = sides;
    if stop.rolled_back || op == PairOp::Compress {
        // An archive arrives whole or not at all.
        assert_eq!(left, &tree::whole(carried, FROM), "the source's side after it");
        assert_eq!(arrived, &tree::empty(TO), "the destination's side after it");
        return;
    }
    tree::assert_only_whole_items(carried, TO, arrived);
    if op == PairOp::Move {
        tree::assert_only_whole_items(carried, FROM, left);
        tree::assert_nothing_lost(carried, left, arrived);
    } else {
        assert_eq!(left, &tree::whole(carried, FROM), "the source's side after it");
    }
    for item in &stop.items {
        // The app takes an item off the list of what's left to do on this word.
        let lines = tree::lines_of(carried, item.name);
        let missing: Vec<_> = lines
            .iter()
            .filter(|line| !arrived.contains(&format!("{TO}/{line}")))
            .collect();
        assert!(missing.is_empty(), "it says {} arrived, without {missing:?}", item.name);
        let still_there: Vec<_> = lines
            .iter()
            .filter(|line| left.contains(&format!("{FROM}/{line}")))
            .collect();
        assert!(
            !item.source_removed || still_there.is_empty(),
            "it says the original of {} is gone, and it still has {still_there:?}",
            item.name
        );
    }
    let there = tree::files_in(arrived);
    assert!(
        there >= stop.landed_before,
        "what arrived stays: {} files had landed before the stop, and {there} are there",
        stop.landed_before
    );
    // A stopped move keeps an original until its copy is proven, so it can have landed more than it moved.
    let agrees = match op {
        PairOp::Move => there >= stop.files,
        _ => there == stop.files,
    };
    assert!(
        agrees,
        "what arrived stays: it says {} files, and {there} are there",
        stop.files
    );
    if op == PairOp::Move {
        let gone = tree::files_in(&tree::whole(carried, FROM)) - tree::files_in(left);
        // A folder the drive renames whole is one to the engine, so more can be gone than it says.
        assert!(
            gone >= stop.files,
            "files it says it moved: {}, originals that are gone: {gone}",
            stop.files
        );
    }
}

/// An engine that writes an operation log, for a cell that undoes what it did.
pub(super) struct Undoing {
    log: TestOperationLog,
    pub(super) engine: Operations,
}

impl Undoing {
    pub(super) fn new() -> Self {
        let log = TestOperationLog::opened("transfer-table-undo");
        let engine = engine_journaling_into(&log);
        Self { log, engine }
    }

    /// Undoes `started` from the log, the way the app does.
    pub(super) async fn undo(&self, started: &Started) {
        self.log.writer().flush_blocking().expect("the journal is written");
        let events = Arc::new(CollectorEventSink::new());
        let report = self
            .engine
            .undo_operations(
                std::slice::from_ref(&started.id),
                Initiator::User,
                Arc::clone(&events) as Arc<dyn OperationEventSink>,
            )
            .await;
        let [undone] = &report.operations[..] else {
            panic!("one operation is undone: {report:?}");
        };
        assert_eq!(undone.refusal, None, "the log offers the undo");
        assert_eq!(undone.final_state, Some(RollbackState::RolledBack), "{undone:?}");
        assert_eq!(undone.skipped, 0, "nothing is left alone: {undone:?}");
    }
}
