//! An undo's report comes after its reversal left the queue. A caller acts on the report at once
//! (`operations_rollback` asks the queue whether the next id it's given still runs), so a report
//! that overtook the settle found the finished reversal still listed as running.

use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use cmdr_fs::ignore_poison::IgnorePoison;
use cmdr_fs::testing::wait_until_async;
use cmdr_fs::volume::InMemoryVolume;
use cmdr_operation_log::OperationLog;
use cmdr_operation_log::store::operation_log_db_path;
use cmdr_operation_log::types::{Initiator, OperationId};

use super::analytics_tests::seed_rename;
use super::test_support::*;
use crate::Operations;
use crate::host::testing::FakeVolumes;
use crate::host::{EngineEvents, InstantMutationFact, OperationErrorReport};
use crate::testing::CollectorEventSink;
use crate::types::{
    LeftoversKeptEvent, OperationsChanged, WriteConflictCompareProgressEvent, WriteConflictComparedEvent,
    WriteProgressEvent,
};
use cmdr_operation_log::rollback::RollbackReport;

/// Holds the settling reversal at the moment the queue empties, until the test lets it go.
struct HeldAtTheEmptyQueue {
    reached: Mutex<Option<Sender<()>>>,
    release: Mutex<Receiver<()>>,
}

impl EngineEvents for HeldAtTheEmptyQueue {
    fn operations_changed(&self, snapshot: OperationsChanged) {
        if !snapshot.operations.is_empty() {
            return;
        }
        if let Some(reached) = self.reached.lock_ignore_poison().take() {
            let _ = reached.send(());
            let _ = self.release.lock_ignore_poison().recv_timeout(Duration::from_secs(10));
        }
    }
    fn volumes_busy_changed(&self, _: Vec<String>) {}
    fn transfer_started(&self, _: &[String]) {}
    fn transfer_finished(&self, _: &[String]) {}
    fn leftovers_kept(&self, _: LeftoversKeptEvent) {}
    fn instant_mutation_settled(&self, _: InstantMutationFact) {}
    fn rollback_settled(&self, _: Initiator, _: bool, _: &RollbackReport) {}
    fn error_report(&self, _: OperationErrorReport) {}
    fn scan_wait_progress(&self, _: WriteProgressEvent) {}
    fn conflict_compare_progress(&self, _: WriteConflictCompareProgressEvent) {}
    fn conflict_compared(&self, _: WriteConflictComparedEvent) {}
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_undo_reports_once_its_reversal_has_left_the_queue() {
    let dir = tempfile::tempdir().expect("tempdir");
    let log = OperationLog::detached();
    log.open(&operation_log_db_path(dir.path()), &|_| None)
        .expect("open the log");
    let writer = log.writer().expect("an opened log has a writer");
    let (reached_tx, reached) = channel();
    let (release, release_rx) = channel();
    let events = Arc::new(HeldAtTheEmptyQueue {
        reached: Mutex::new(Some(reached_tx)),
        release: Mutex::new(release_rx),
    });
    let volumes = Arc::new(FakeVolumes::default());
    let engine = Operations::builder(volumes.clone(), events).operation_log(log).build();
    let v = Arc::new(InMemoryVolume::new("V"));
    volumes.register("v", v.clone());
    put(&v, "/b.txt", b"data").await;
    seed_rename(&writer, "op", vec![file_unit(0, "v", "/a.txt", "v", "/b.txt", 4)]);

    let undoing = engine.clone();
    let mut undo = tokio::spawn(async move {
        undoing
            .undo_operations(
                &[OperationId::from_wire("op")],
                Initiator::User,
                Arc::new(CollectorEventSink::new()) as _,
            )
            .await
    });
    wait_until_async(Duration::from_secs(10), "the queue to empty", || {
        reached.try_recv().is_ok()
    })
    .await;

    // Still settling, so nobody may hear the outcome yet.
    assert!(
        tokio::time::timeout(Duration::from_millis(100), &mut undo)
            .await
            .is_err(),
        "the undo reported before its reversal finished settling"
    );
    release.send(()).expect("the reversal is waiting");

    assert_eq!(undo.await.expect("the undo runs to its end").restored, 1);
    assert!(engine.list_operations().is_empty());
}
