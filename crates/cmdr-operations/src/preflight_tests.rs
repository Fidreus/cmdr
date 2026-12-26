//! The start's one pass over its sources: what it reads, what it reports, and
//! where it stops.

use cmdr_operation_log::types::OperationId;
use std::path::PathBuf;
use std::time::Duration;

use cmdr_fs::ignore_poison::IgnorePoison;
use cmdr_fs::testing::TestDir;

use super::{Preflight, SourceEntry, read_sources, refuse_missing};
use crate::event_sinks::CollectorEventSink;
use crate::testing::TestOperations;
use crate::types::{WriteOperationError, WriteOperationPhase, WriteOperationType};

/// `count` empty files in a fresh folder.
fn files(dir: &TestDir, count: usize) -> Vec<PathBuf> {
    (0..count)
        .map(|i| {
            let path = dir.join(format!("file-{i:04}.txt"));
            std::fs::write(&path, b"").expect("a fixture file");
            path
        })
        .collect()
}

/// A Cancel pressed while a big start checks its sources lands at the next check,
/// ❌ never after the last source: at 200,000 sources the passes ran ~25 s with no
/// check at all (#1952). The op says it was cancelled, having touched nothing.
#[test]
fn a_cancel_stops_the_pass_at_its_next_check() {
    let engine = TestOperations::new();
    let dir = TestDir::new("preflight_cancel");
    let sources = files(&dir, 300);
    let op = engine.register("preflight-cancel");
    engine.cancel_write_operation(op.id(), false);
    let events = CollectorEventSink::new();

    let operation_id = OperationId::from_wire("preflight-cancel");
    let mut preflight = Preflight::new(
        &events,
        &operation_id,
        WriteOperationType::Move,
        op.state(),
        sources.len(),
    );
    let mut read = 0;
    let result = super::each_source(&sources, Some(&mut preflight), |source| {
        read += 1;
        SourceEntry::read(source)
    });

    assert!(matches!(result, Err(WriteOperationError::Cancelled { .. })));
    assert_eq!(read, super::CHECK_EVERY, "it stops at its first check");
    let cancelled = events.cancelled.lock_ignore_poison();
    assert_eq!(cancelled.len(), 1, "the op's own write-cancelled, once");
    assert_eq!(cancelled[0].files_processed, 0);
}

/// The dialog shows "n of total" while the pass runs: `Preparing`, the count of
/// sources checked, and the total, which is known here.
#[test]
fn the_pass_reports_how_many_sources_it_checked_of_all_of_them() {
    let engine = TestOperations::new();
    let dir = TestDir::new("preflight_progress");
    let sources = files(&dir, 5);
    // A zero interval: every source is a tick.
    let op = engine.register_state(
        "preflight-progress",
        std::sync::Arc::new(engine.new_operation_state(Duration::ZERO)),
    );
    let events = CollectorEventSink::new();

    let operation_id = OperationId::from_wire("preflight-progress");
    let mut preflight = Preflight::new(
        &events,
        &operation_id,
        WriteOperationType::Copy,
        op.state(),
        sources.len(),
    );
    let entries = read_sources(&sources, Some(&mut preflight)).expect("nothing stops it");

    assert_eq!(entries.len(), 5);
    let progress = events.progress.lock_ignore_poison();
    assert!(!progress.is_empty(), "it reports while it reads");
    assert!(
        progress
            .iter()
            .all(|event| event.phase == WriteOperationPhase::Preparing)
    );
    assert!(progress.iter().all(|event| event.files_total == 5));
    assert_eq!(progress.last().map(|event| event.files_done), Some(5));
    assert!(
        progress.iter().all(|event| event.bytes_total == 0),
        "no bytes: it counts sources"
    );
}

/// One read answers every question about a source: there, gone, unreadable, a real
/// folder, or a link (to a folder or to nothing).
#[cfg(unix)]
#[test]
fn one_read_tells_each_kind_of_source_apart() {
    let dir = TestDir::new("preflight_kinds");
    let folder = dir.join("folder");
    std::fs::create_dir(&folder).expect("a folder");
    let link_to_folder = dir.join("link-to-folder");
    cmdr_fs::testing::symlink(&folder, &link_to_folder).expect("a link");
    let broken_link = dir.join("broken-link");
    cmdr_fs::testing::symlink(dir.join("nothing-here"), &broken_link).expect("a broken link");
    let gone = dir.join("gone.txt");

    let entries = read_sources(
        &[
            folder.clone(),
            link_to_folder.clone(),
            broken_link.clone(),
            gone.clone(),
        ],
        None,
    )
    .expect("no preflight, no stop");

    assert!(entries[0].is_real_directory());
    assert!(!entries[1].is_real_directory(), "a link is a leaf to a move");
    assert!(
        entries[1].followed().is_some_and(|meta| meta.is_dir()),
        "followed, it leads to a folder"
    );
    assert!(entries[2].lstat().is_some(), "a broken link is still there");
    assert!(!entries[2].is_gone());
    assert!(entries[3].is_gone());
    assert!(matches!(
        refuse_missing(&entries),
        Err(WriteOperationError::SourceNotFound { path }) if path.ends_with("gone.txt")
    ));
}
