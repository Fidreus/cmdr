//! A hand-built before/after pair per clause: the violation trips exactly that
//! clause's message, and the lawful twin beside it passes, so no clause is
//! stricter than the contract it states.

use std::panic::{AssertUnwindSafe, catch_unwind};

use super::super::snapshot::{Node, Snapshot};
use super::*;
use crate::types::{RecoveredOriginal, WriteOperationType};

const A: &str = "test_side_a";
const B: &str = "test_side_b";
/// A scratch name, as `cmdr_fs::staging` mints one.
const TEMP: &str = "/dest/one.txt.cmdr-tmp-00000000-0000-0000-0000-000000000001";

fn file(bytes: &[u8]) -> Node {
    Node::File {
        bytes: bytes.to_vec(),
        modified: Some(1_600_000_000),
    }
}

fn snapshot(entries: &[(&str, &str, Node)]) -> Snapshot {
    let mut snapshot = Snapshot::new();
    snapshot.insert_volume(A);
    snapshot.insert_volume(B);
    for (volume, path, node) in entries {
        snapshot.insert(volume, path, node.clone());
    }
    snapshot
}

/// The starting pair most cells share: `/src/one.txt` on A, and on B a
/// destination folder holding a dest-only `keep.txt`.
fn start() -> Vec<(&'static str, &'static str, Node)> {
    vec![
        (A, "/src", Node::Dir),
        (A, "/src/one.txt", file(b"a001|one")),
        (B, "/dest", Node::Dir),
        (B, "/dest/keep.txt", file(b"b002|keep")),
    ]
}

fn with(mut entries: Vec<(&'static str, &'static str, Node)>, more: &[(&'static str, &'static str, Node)]) -> Snapshot {
    entries.extend(more.iter().cloned());
    snapshot(&entries)
}

fn without(entries: Vec<(&'static str, &'static str, Node)>, gone: &[&str]) -> Vec<(&'static str, &'static str, Node)> {
    entries
        .into_iter()
        .filter(|(_, path, _)| !gone.contains(path))
        .collect()
}

fn transfer(is_move: bool, policy: ConflictResolution) -> StepAct {
    StepAct::Transfer(Transfer {
        is_move,
        source_volume: A.to_owned(),
        sources: vec!["/src/one.txt".to_owned()],
        dest_volume: B.to_owned(),
        dest_folder: "/dest".to_owned(),
        policy,
        answer: ConflictResolution::Skip,
    })
}

fn complete(operation_type: WriteOperationType) -> WriteCompleteEvent {
    WriteCompleteEvent::all_skipped("op", operation_type, 0)
}

fn judge(before: &Snapshot, after: &Snapshot, act: &StepAct, outcome: Outcome<'_>) -> Judged {
    assert_step_was_safe(before, after, act, outcome, &Leniency::default())
}

/// Runs `judge` and asserts it panicked with a message leading with `message`.
fn trips(message: &str, judge: impl FnOnce()) {
    let panic = catch_unwind(AssertUnwindSafe(judge)).expect_err("the clause should have fired");
    let text = panic
        .downcast_ref::<String>()
        .cloned()
        .or_else(|| panic.downcast_ref::<&str>().map(|text| (*text).to_owned()))
        .unwrap_or_default();
    assert!(text.starts_with(message), "expected {message:?}, got: {text}");
}

#[test]
fn a_delivered_copy_passes_every_clause() {
    let before = snapshot(&start());
    let after = with(start(), &[(B, "/dest/one.txt", file(b"a001|one"))]);
    let event = complete(WriteOperationType::Copy);
    let judged = judge(
        &before,
        &after,
        &transfer(false, ConflictResolution::Stop),
        Outcome::Complete(&event),
    );
    assert_eq!(judged.deliveries_checked, 1);
    assert_eq!(judged.dest_only_checked, 1);
}

#[test]
fn clause_1_a_byte_gone_from_every_volume_is_lost() {
    let entries = with(start(), &[(B, "/other.txt", file(b"b003|other"))]);
    let after = snapshot(&without(start(), &["/src/one.txt"]));
    let act = StepAct::Delete {
        volume: A.to_owned(),
        targets: vec!["/src/one.txt".to_owned()],
    };
    trips(USER_BYTES_LOST, || {
        judge(&entries, &after, &act, Outcome::NoOperation);
    });
    // The delete's own target is authorized; the bystander was not.
    let lawful = with(
        without(start(), &["/src/one.txt"]),
        &[(B, "/other.txt", file(b"b003|other"))],
    );
    let judged = judge(&entries, &lawful, &act, Outcome::NoOperation);
    assert_eq!(judged.released, vec![b"a001|one".to_vec()]);
}

#[test]
fn clause_1_a_byte_only_under_a_scratch_name_counts_as_lost_unless_reported() {
    // A delete of `/src/one.txt`, after which the bystander `/dest/keep.txt`
    // sits only under a scratch name.
    let before = snapshot(&start());
    let after = with(
        without(start(), &["/src/one.txt", "/dest/keep.txt"]),
        &[(B, TEMP, file(b"b002|keep"))],
    );
    let act = StepAct::Delete {
        volume: A.to_owned(),
        targets: vec!["/src/one.txt".to_owned()],
    };
    trips(USER_BYTES_LOST, || {
        judge(&before, &after, &act, Outcome::NoOperation);
    });
    // Reported as a group of complete new data on B, it's accounted for (and
    // the same group reports the temp, so clause 8 holds too).
    let reported = WriteCancelledEvent {
        operation_id: "op".to_owned(),
        operation_type: WriteOperationType::Delete,
        files_processed: 0,
        rollback: crate::types::CancelRollback::none().with_staged_leftovers(vec![StagedLeftovers {
            fate: crate::types::StagedLeftoverFate::LandsWhenBack,
            count: 1,
            example_name: "keep.txt".to_owned(),
            volume_name: B.to_owned(),
        }]),
    };
    let judged = judge(&before, &after, &act, Outcome::Cancelled(&reported));
    assert_eq!(judged.accounted, vec![b"b002|keep".to_vec()]);
    // Named by path, as `NewDataKeptAt` does, it's accounted for too.
    let kept = WriteErrorEvent {
        operation_id: "op".to_owned(),
        operation_type: WriteOperationType::Delete,
        error: WriteOperationError::NewDataKeptAt {
            path: "/dest/keep.txt".to_owned(),
            kept_at: TEMP.to_owned(),
            message: cmdr_fs::error_detail::ErrorDetail::path("/dest/keep.txt"),
        },
        progress_at_stop: None,
    };
    judge(&before, &after, &act, Outcome::Failed(&kept));
}

#[test]
fn clause_1_a_rescue_name_counts_only_when_the_outcome_names_it() {
    // A file the before snapshot held only at a user's name now sits only
    // under a fresh ` (recovered)` name.
    let before = with(start(), &[(B, "/dest/one.txt", file(b"b004|old"))]);
    let after = with(start(), &[(B, "/dest/one (recovered).txt", file(b"b004|old"))]);
    let act = transfer(false, ConflictResolution::Skip);
    trips(USER_BYTES_LOST, || {
        judge(&before, &after, &act, Outcome::NoOperation);
    });
    let named = WriteCancelledEvent {
        operation_id: "op".to_owned(),
        operation_type: WriteOperationType::Copy,
        files_processed: 0,
        rollback: crate::types::CancelRollback::none().with_recovered(vec![RecoveredOriginal {
            path: "/dest/one.txt".to_owned(),
            kept_at: "/dest/one (recovered).txt".to_owned(),
        }]),
    };
    let judged = judge(&before, &after, &act, Outcome::Cancelled(&named));
    assert_eq!(judged.accounted, vec![b"b004|old".to_vec()]);
}

#[test]
fn clause_2_a_dest_only_file_gone_trips_it() {
    let before = snapshot(&start());
    let after = with(
        without(start(), &["/dest/keep.txt"]),
        &[(B, "/dest/one.txt", file(b"a001|one"))],
    );
    trips(DEST_ONLY_CHANGED, || {
        judge(
            &before,
            &after,
            &transfer(false, ConflictResolution::Stop),
            Outcome::NoOperation,
        );
    });
}

#[test]
fn clause_3_a_copy_that_rewrote_its_source_trips_it() {
    let before = snapshot(&start());
    let mut changed = without(start(), &["/src/one.txt"]);
    changed.push((A, "/src/one.txt", file(b"a001|changed")));
    changed.push((B, "/dest/one.txt", file(b"a001|one")));
    let after = snapshot(&changed);
    trips(COPY_CHANGED_SOURCE, || {
        judge(
            &before,
            &after,
            &transfer(false, ConflictResolution::Stop),
            Outcome::NoOperation,
        );
    });
}

#[test]
fn clause_4_a_completed_copy_missing_its_delivery_trips_it() {
    let before = snapshot(&start());
    let event = complete(WriteOperationType::Copy);
    trips(DELIVERY_MISSING, || {
        judge(
            &before,
            &before,
            &transfer(false, ConflictResolution::Stop),
            Outcome::Complete(&event),
        );
    });
}

#[test]
fn clause_4_follows_the_policy_on_a_file_clash() {
    let before = with(start(), &[(B, "/dest/one.txt", file(b"b004|dest"))]);
    let event = complete(WriteOperationType::Copy);
    // Skip keeps the dest's bytes: an untouched destination is the delivery.
    judge(
        &before,
        &before,
        &transfer(false, ConflictResolution::Skip),
        Outcome::Complete(&event),
    );
    // Overwrite owes the source's bytes there.
    trips(DELIVERY_MISSING, || {
        judge(
            &before,
            &before,
            &transfer(false, ConflictResolution::Overwrite),
            Outcome::Complete(&event),
        );
    });
    // Rename owes the source's bytes at a sibling, and the dest's kept.
    let renamed = with(
        start(),
        &[
            (B, "/dest/one.txt", file(b"b004|dest")),
            (B, "/dest/one (1).txt", file(b"a001|one")),
        ],
    );
    judge(
        &before,
        &renamed,
        &transfer(false, ConflictResolution::Rename),
        Outcome::Complete(&event),
    );
    // OverwriteSmaller: the dest (9 bytes) isn't smaller than the source (8), so it skips.
    judge(
        &before,
        &before,
        &transfer(false, ConflictResolution::OverwriteSmaller),
        Outcome::Complete(&event),
    );
}

#[test]
fn clause_4_a_completed_move_that_left_an_unreported_source_trips_it() {
    let before = snapshot(&start());
    let after = with(start(), &[(B, "/dest/one.txt", file(b"a001|one"))]);
    let mut event = complete(WriteOperationType::Move);
    trips(DELIVERY_MISSING, || {
        judge(
            &before,
            &after,
            &transfer(true, ConflictResolution::Stop),
            Outcome::Complete(&event),
        );
    });
    event.files_skipped = 1;
    judge(
        &before,
        &after,
        &transfer(true, ConflictResolution::Stop),
        Outcome::Complete(&event),
    );
}

#[test]
fn clause_5_a_move_that_removed_an_unlanded_source_trips_it() {
    let before = snapshot(&start());
    let after = snapshot(&without(start(), &["/src/one.txt"]));
    trips(MOVE_REMOVED_UNLANDED, || {
        judge(
            &before,
            &after,
            &transfer(true, ConflictResolution::Stop),
            Outcome::NoOperation,
        );
    });
}

#[test]
fn clause_8_a_temp_nothing_reports_trips_it_unless_the_volume_refuses_deletes() {
    let before = snapshot(&start());
    let after = with(
        start(),
        &[(B, "/dest/one.txt", file(b"a001|one")), (B, TEMP, file(b"a001|one"))],
    );
    let event = complete(WriteOperationType::Copy);
    let act = transfer(false, ConflictResolution::Stop);
    trips(TEMP_UNREPORTED, || {
        judge(&before, &after, &act, Outcome::Complete(&event));
    });
    let refusing = Leniency {
        deletes_refused: vec![B.to_owned()],
    };
    assert_step_was_safe(&before, &after, &act, Outcome::Complete(&event), &refusing);
}

#[test]
fn the_program_check_catches_a_loss_split_across_steps() {
    let start = snapshot(&start());
    let mut watch = ProgramWatch::new(start.clone());
    watch.observe(&Judged::default());
    let end = snapshot(&without(self::start(), &["/dest/keep.txt"]));
    trips(USER_BYTES_LOST, || watch.assert_nothing_lost(&end));
    watch.observe(&Judged {
        released: vec![b"b002|keep".to_vec()],
        ..Judged::default()
    });
    watch.assert_nothing_lost(&end);
}
