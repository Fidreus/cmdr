//! A move an agent started (`StartAnswers`): a folder that meets a folder is skipped instead of
//! merged, and with `requires_rollbackable` a clash met after the check never voids the undo.
//! A person's move keeps merging (`move_journal_tests.rs` pins that).

use std::path::PathBuf;

use super::journal_tests::MoveLoop;
use crate::types::{ConflictResolution, DestinationEntry, SkipCause, WriteOperationConfig};
use cmdr_operation_log::rollback::RollbackRefusal;
use cmdr_operation_log::types::{NotRollbackableReason, RollbackState};

fn config(resolution: ConflictResolution) -> WriteOperationConfig {
    WriteOperationConfig {
        conflict_resolution: resolution,
        ..Default::default()
    }
}

/// Where the album's rows are named in the op's journal, whatever side they're on.
fn journaled_names(fixture: &MoveLoop) -> Vec<String> {
    let mut names: Vec<String> = fixture
        .items()
        .iter()
        .map(|item| item.source_path.rsplit('/').next().unwrap_or_default().to_string())
        .collect();
    names.sort();
    names
}

/// `src/solo.txt` moves; `src/album` meets the destination's `album`.
fn a_move_where_a_folder_meets_a_folder(fixture: &MoveLoop) -> Vec<PathBuf> {
    let solo = fixture.write("src/solo.txt", b"SOLO");
    let album = fixture.path("src/album");
    fixture.write("src/album/fresh.txt", b"SRC-fresh");
    fixture.write("dst/album/keep.txt", b"DEST-keep");
    vec![solo, album]
}

#[tokio::test]
async fn a_same_fs_agent_move_skips_a_folder_that_meets_a_folder_and_stays_rollbackable() {
    let fixture = MoveLoop::new("op-agent-folder").as_agent(true);
    let sources = a_move_where_a_folder_meets_a_folder(&fixture);

    fixture.move_same_fs(&sources, &fixture.path("dst"), &config(ConflictResolution::Skip));

    assert_eq!(fixture.read("dst/solo.txt"), "SOLO", "the rest of the move ran");
    assert_eq!(
        fixture.read("src/album/fresh.txt"),
        "SRC-fresh",
        "the folder stays where it was"
    );
    assert_eq!(fixture.read("dst/album/keep.txt"), "DEST-keep");
    assert!(
        !fixture.exists("dst/album/fresh.txt"),
        "nothing was merged into the destination's folder"
    );
    assert_eq!(fixture.op_row().rollback_state, RollbackState::Rollbackable);

    let report = fixture
        .attempt_rollback()
        .await
        .expect("a skipped folder leaves nothing to refuse");
    assert_eq!(report.reversed, 1);
    assert_eq!(fixture.read("src/solo.txt"), "SOLO", "the moved file came home");
    assert_eq!(
        fixture.read("dst/album/keep.txt"),
        "DEST-keep",
        "the destination's own file never moved"
    );
}

#[tokio::test]
async fn a_skipped_folder_is_named_in_the_skip_list_with_the_folder_that_stayed() {
    let fixture = MoveLoop::new("op-agent-skip-list").as_agent(true);
    let sources = a_move_where_a_folder_meets_a_folder(&fixture);
    let state = fixture.state();

    fixture.move_same_fs_on(
        &state,
        &sources,
        &fixture.path("dst"),
        &config(ConflictResolution::Skip),
    );

    let skipped = state.skips.snapshot();
    assert_eq!(skipped.total, 1);
    assert_eq!(skipped.items[0].path, fixture.path("src/album").to_string_lossy());
    assert!(
        matches!(
            skipped.items[0].reason,
            SkipCause::Conflict {
                destination: DestinationEntry::Folder,
                ..
            }
        ),
        "the reason names a folder at the destination: {:?}",
        skipped.items[0].reason
    );
}

/// The two file shapes that stay folder-free: a person's Skip still voids a cross-FS move, as it
/// always did, because phase 2 journaled the source's rows against the clashing name.
#[tokio::test]
async fn a_cross_fs_skip_without_the_flag_still_voids_the_undo() {
    let fixture = MoveLoop::new("op-agent-no-flag").as_agent(false);
    fixture.write("src/notes.txt", b"SRC");
    fixture.write("src/other.txt", b"OTHER");
    fixture.write("dst/notes.txt", b"DEST");

    fixture.move_cross_fs(
        &[fixture.path("src/notes.txt"), fixture.path("src/other.txt")],
        &fixture.path("dst"),
        &config(ConflictResolution::Skip),
    );

    assert_eq!(fixture.read("dst/notes.txt"), "DEST");
    assert_eq!(fixture.op_row().rollback_state, RollbackState::NotRollbackable);
    assert_eq!(
        fixture.attempt_rollback().await.expect_err("refused at the gate"),
        RollbackRefusal::NotRollbackable(NotRollbackableReason::StagedConflictResolved)
    );
}

#[tokio::test]
async fn a_cross_fs_skip_with_the_flag_retracts_the_staged_rows_and_stays_rollbackable() {
    let fixture = MoveLoop::new("op-agent-retract").as_agent(true);
    fixture.write("src/notes.txt", b"SRC");
    fixture.write("src/other.txt", b"OTHER");
    fixture.write("dst/notes.txt", b"DEST");

    fixture.move_cross_fs(
        &[fixture.path("src/notes.txt"), fixture.path("src/other.txt")],
        &fixture.path("dst"),
        &config(ConflictResolution::Skip),
    );

    assert_eq!(fixture.read("dst/notes.txt"), "DEST", "the clash was skipped");
    assert_eq!(fixture.read("src/notes.txt"), "SRC", "its source stays");
    assert_eq!(fixture.read("dst/other.txt"), "OTHER", "the rest moved");
    assert_eq!(fixture.op_row().rollback_state, RollbackState::Rollbackable);
    assert_eq!(
        journaled_names(&fixture),
        vec!["other.txt"],
        "no row names the destination the skipped file never reached"
    );

    let report = fixture.attempt_rollback().await.expect("the op reverses");
    assert_eq!(report.reversed, 1);
    assert_eq!(fixture.read("src/other.txt"), "OTHER", "the moved file came home");
    assert_eq!(
        fixture.read("dst/notes.txt"),
        "DEST",
        "the stranger's file is never carried off"
    );
    assert_eq!(fixture.read("src/notes.txt"), "SRC");
}

#[tokio::test]
async fn a_cross_fs_agent_move_skips_a_folder_that_meets_a_folder_and_stays_rollbackable() {
    let fixture = MoveLoop::new("op-agent-cross-folder").as_agent(true);
    let sources = a_move_where_a_folder_meets_a_folder(&fixture);
    fixture.write("src/album/deep/more.txt", b"SRC-more");

    fixture.move_cross_fs(&sources, &fixture.path("dst"), &config(ConflictResolution::Skip));

    assert_eq!(fixture.read("dst/solo.txt"), "SOLO");
    assert_eq!(
        fixture.read("src/album/fresh.txt"),
        "SRC-fresh",
        "the skipped folder's source stays whole"
    );
    assert_eq!(fixture.read("src/album/deep/more.txt"), "SRC-more");
    assert_eq!(fixture.read("dst/album/keep.txt"), "DEST-keep");
    assert!(!fixture.exists("dst/album/fresh.txt"), "nothing merged");
    assert_eq!(fixture.op_row().rollback_state, RollbackState::Rollbackable);

    let report = fixture.attempt_rollback().await.expect("the op reverses");
    assert_eq!(report.reversed, 1, "only the file that moved");
    assert_eq!(fixture.read("src/solo.txt"), "SOLO");
    assert_eq!(fixture.read("dst/album/keep.txt"), "DEST-keep");
}

/// A kept-both name is a rename-aside at the landing, which phase 2's rows can't follow. An op that
/// must stay rollbackable skips the item there instead, and says so.
#[tokio::test]
async fn a_cross_fs_clash_under_keep_both_with_the_flag_is_skipped_not_renamed_aside() {
    let fixture = MoveLoop::new("op-agent-keep-both").as_agent(true);
    fixture.write("src/notes.txt", b"SRC");
    fixture.write("dst/notes.txt", b"DEST");

    fixture.move_cross_fs(
        &[fixture.path("src/notes.txt")],
        &fixture.path("dst"),
        &config(ConflictResolution::Rename),
    );

    assert_eq!(fixture.names_in("dst"), vec!["notes.txt"], "nothing landed beside it");
    assert_eq!(fixture.read("src/notes.txt"), "SRC");
    assert_eq!(fixture.op_row().rollback_state, RollbackState::Rollbackable);
}

/// Without the flag, a kept-both clash is today's: renamed aside, and the undo refused.
#[tokio::test]
async fn a_cross_fs_clash_under_keep_both_without_the_flag_is_renamed_aside_as_before() {
    let fixture = MoveLoop::new("op-agent-keep-both-plain").as_agent(false);
    fixture.write("src/notes.txt", b"SRC");
    fixture.write("dst/notes.txt", b"DEST");

    fixture.move_cross_fs(
        &[fixture.path("src/notes.txt")],
        &fixture.path("dst"),
        &config(ConflictResolution::Rename),
    );

    assert_eq!(fixture.names_in("dst").len(), 2, "kept both");
    assert_eq!(fixture.op_row().rollback_state, RollbackState::NotRollbackable);
}
