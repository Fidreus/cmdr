//! A cancel that lands while an archive prompt still gathers what it shows: the
//! question must not go up, or the operation parks on one nobody is there to answer.
//! The twins for the other engines: `../transfer/volume/conflict_cancel_tests.rs`.

use std::time::Duration;

use cmdr_archive::{ArchiveFormat, BytesSource};
use cmdr_fs::app_path;
use cmdr_fs::app_path::AppPath;
use cmdr_fs::entry::FileEntry;
use cmdr_fs::ignore_poison::IgnorePoison;
use cmdr_fs::volume::{InMemoryVolume, Volume, VolumeError};
use cmdr_operation_log::types::OperationId;

use super::super::fresh_plan::plan_sources;
use super::*;
use crate::event_sinks::CollectorEventSink;
use crate::testing::{TestOperations, app_path_buf};

const PATIENCE: Duration = Duration::from_secs(5);

/// An empty zip's index: the clash below is with a file the batch planned itself.
fn empty_index() -> ArchiveIndex {
    let mut empty_zip = b"PK\x05\x06".to_vec();
    empty_zip.resize(22, 0);
    ArchiveIndex::parse(Arc::new(BytesSource::new(empty_zip)), ArchiveFormat::Zip, None).expect("an empty zip")
}

/// Copying into an archive: its planner has no cancel check of its own before the
/// question, so an operation already stopped is the whole case.
#[test]
fn a_clash_in_an_archive_of_a_stopped_operation_asks_nothing() {
    for rollback in [false, true] {
        let engine = TestOperations::new();
        let operation = engine.register("op-archive-stopped");
        engine.cancel_write_operation(operation.id(), rollback);

        let (state, events) = (Arc::clone(operation.state()), Arc::new(CollectorEventSink::new()));
        let sink = Arc::clone(&events);
        let (answer, answered) = std::sync::mpsc::channel();
        // On its own thread: without the check it blocks for good.
        let _planner = std::thread::spawn(move || {
            let clash = ArchiveClash {
                inner: "a.txt",
                src_path: Path::new("/later/a.txt"),
                incoming: IncomingItem::Leaf,
                destination_is_directory: false,
                planned_source: Some(Path::new("/earlier/a.txt")),
            };
            let asked = prompt_archive_conflict(
                &*sink,
                &OperationId::from_wire("op-archive-stopped"),
                &state,
                &empty_index(),
                clash,
                Path::new("/a.zip"),
            );
            let _ = answer.send((
                matches!(asked, Err(EditError::Cancelled)),
                state.conflict_slot.is_awaiting(),
            ));
        });

        let (cancelled, still_asking) = answered.recv_timeout(PATIENCE).expect("the planner ends");
        assert!(cancelled, "rollback={rollback}: reads as the cancel it is");
        assert!(!still_asking, "rollback={rollback}: and holds no question");
        assert!(events.conflicts.lock_ignore_poison().is_empty());
    }
}

/// Cancels its operation when asked for a file's facts, which a compress first does for
/// a repeated name once it's past its own cancel check and about to ask.
struct CancelsWhenAsked {
    inner: Arc<InMemoryVolume>,
    engine: Arc<TestOperations>,
    operation: OperationId,
    asked: std::sync::atomic::AtomicUsize,
}

crate::forward_volume_methods!(impl Volume for CancelsWhenAsked, inner => every_other_method {
    fn as_any(&self) -> &dyn std::any::Any {
        self
    }

    fn get_metadata<'a>(
        &'a self,
        path: &'a AppPath,
    ) -> std::pin::Pin<Box<dyn Future<Output = Result<FileEntry, VolumeError>> + Send + 'a>> {
        // The first is the first item's own stat; the second is the prompt's.
        if self.asked.fetch_add(1, std::sync::atomic::Ordering::SeqCst) == 1 {
            self.engine.cancel_write_operation(&self.operation, false);
        }
        self.inner.get_metadata(path)
    }
});

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_cancel_landing_before_a_repeated_name_is_asked_about_ends_the_compress() {
    let engine = Arc::new(TestOperations::new());
    let operation = OperationId::from_wire("op-repeated-name");
    let inner = InMemoryVolume::new("source");
    for folder in [app_path!("/one"), app_path!("/two")] {
        inner.create_directory(folder).await.expect("a folder");
    }
    for file in [app_path!("/one/a.txt"), app_path!("/two/a.txt")] {
        inner.create_file(file, b"bytes").await.expect("a file");
    }
    let source: Arc<dyn Volume> = Arc::new(CancelsWhenAsked {
        inner: Arc::new(inner),
        engine: Arc::clone(&engine),
        operation,
        asked: Default::default(),
    });
    let registered = engine.register("op-repeated-name");
    let state = registered.state();
    let events = CollectorEventSink::new();

    let planned = tokio::time::timeout(
        PATIENCE,
        plan_sources(
            &source,
            &[app_path_buf("/one/a.txt"), app_path_buf("/two/a.txt")],
            ConflictResolution::Stop,
            state,
            &events,
            &OperationId::from_wire("op-repeated-name"),
            app_path!("/a.zip"),
            &|_| {},
        ),
    )
    .await
    .expect("the plan ends with its operation, rather than waiting for an answer nobody gives");

    assert!(state.work_stopped(), "the cancel landed");
    assert!(matches!(planned, Err(EditError::Cancelled)));
    assert!(events.conflicts.lock_ignore_poison().is_empty());
    assert!(!state.conflict_slot.is_awaiting(), "and holds no question");
}
