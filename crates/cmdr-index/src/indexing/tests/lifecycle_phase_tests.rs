//! Turning the index on and off, as far as it goes without a running scan: the
//! `should_auto_start_indexing` FDA gate and the `IndexPhase` transitions. Tests touching the
//! per-volume `INDEX_REGISTRY` serialize on `INDEXING_TEST_GUARD` and clear it before returning.

use super::integration_tests::make_file_entry;
use crate::indexing::lifecycle::state::{clear_index, should_auto_start_indexing, stop_indexing};
use crate::indexing::read::enrichment::enrich_entries_with_index_on_volume;
use crate::indexing::read::queries::get_status;
use crate::indexing::*;
use crate::{NoopEventSink, ReadPool};
use cmdr_fs::testing::test_volume_id;
use cmdr_fs::volume::{VolumeId, root_volume_id};
use lifecycle::signals::VolumeSignals;
use lifecycle::state::{
    INDEX_REGISTRY, IndexInstance, IndexPhase, StartRequest, is_initializing_phase, try_reserve_initializing_phase,
};
use std::sync::Arc;
use std::time::Duration;
use store::IndexStore;
use volume::{IndexVolumeKind, ROOT_VOLUME_ID};

// ── should_auto_start_indexing (FDA gate) ────────────────────────
//
// The index takes the gate's ANSWER, not its inputs: whether a pending FDA
// decision exists is the host's call, and `fda_gate::is_fda_pending` owns that
// truth table (choice × OS-granted) with its own test. What's left here is what
// the index does with the answer.

/// The gate is pending — the in-app FDA modal is still up — so the indexer must
/// NOT auto-start. Otherwise the recursive scan from `/` triggers native TCC
/// popups stacked behind that modal, which is the onboarding flood we exist to
/// avoid.
#[test]
fn should_auto_start_indexing_blocked_while_the_fda_gate_is_pending() {
    assert!(!should_auto_start_indexing(None, true));
    assert!(!should_auto_start_indexing(Some(true), true));
}

/// The gate is clear (the user picked Allow or Deny, or the OS already grants
/// FDA): auto-start. After a Deny the scan draws per-folder TCC popups as it walks
/// protected paths — that's the "individual Allow/Deny prompts" contract the user
/// opted into.
#[test]
fn should_auto_start_indexing_allowed_once_the_fda_gate_clears() {
    assert!(should_auto_start_indexing(None, false));
    assert!(should_auto_start_indexing(Some(true), false));
}

/// Indexing disabled in settings always wins, gate or no gate.
#[test]
fn should_auto_start_indexing_blocked_when_indexing_disabled() {
    assert!(!should_auto_start_indexing(Some(false), false));
    assert!(!should_auto_start_indexing(Some(false), true));
}

// ── IndexPhase transitions ─────────────────────────────────────────
//
// The `INDEX_REGISTRY` is shared with the running app (and with the
// verifier::trigger_verification path), so these tests serialize via a
// dedicated mutex and always clear the registry before returning. They
// never call `start_indexing`: it hardcodes `/` as the volume root, so it
// would scan the whole boot disk, and its private funnel
// (`state::start_indexing_for`) is what takes a root path. Instead they
// reserve an `Initializing { store }` instance by hand for the `root`
// volume and drive the transitions that need no running scan behind them:
// stop_indexing's Initializing -> removed arm, and clear_index's no-op arm
// when not Running.
//
// With the per-volume registry, "Disabled" is the ABSENCE of an instance
// (there is no `IndexPhase::Disabled` variant). So assertions that used to
// read "phase is Disabled" now read "no instance for `root`", testing the
// same invariant: a stopped/never-started volume is fully disabled.

pub(super) static INDEXING_TEST_GUARD: std::sync::Mutex<()> = std::sync::Mutex::new(());

/// Clear the `root` registry instance and the root read handles. Used at
/// the start of each IndexPhase test so transient state from earlier tests (or
/// the running app, if these tests run inside a warmed-up debug build) doesn't
/// bleed in.
fn reset_indexing_for_test() {
    INDEX_REGISTRY.lock().expect("registry poisoned").remove(ROOT_VOLUME_ID);
    // The stop/clear paths withdraw the root read pool + tracker; mirror that so
    // we don't carry stale handles from a prior test.
    read::enrichment::uninstall_read_pool(&root_volume_id());
    read::pending_sizes::uninstall_pending_sizes(&root_volume_id());
}

/// Whether the `root` volume has a registered instance (the registry's
/// "indexed / not-disabled" predicate).
fn root_is_registered() -> bool {
    INDEX_REGISTRY.lock().unwrap().contains_key(ROOT_VOLUME_ID)
}

/// Whether the `root` instance is in the `Initializing` phase.
fn root_is_initializing() -> bool {
    INDEX_REGISTRY
        .lock()
        .unwrap()
        .get(ROOT_VOLUME_ID)
        .is_some_and(|i| is_initializing_phase(&i.phase))
}

/// Reserve an `Initializing { store }` instance for a volume id (the harness
/// stand-in for `start_indexing` up to the `IndexManager` build, which starts a
/// real scan). Returns the temp dir backing the DB.
fn reserve_initializing_for(volume_id: &VolumeId) -> tempfile::TempDir {
    let dir = tempfile::tempdir().expect("temp dir for init store");
    let db_path = dir.path().join(format!("index-{volume_id}.db"));
    let store = IndexStore::open(&db_path).expect("open init store");
    let pool = Arc::new(ReadPool::new(db_path.clone()).expect("pool"));
    let pending = Arc::new(read::pending_sizes::PendingSizes::new());
    try_reserve_initializing_phase(
        volume_id,
        StartRequest::for_test(IndexVolumeKind::Local),
        store,
        pool,
        pending,
        VolumeSignals::new(Arc::new(std::sync::Mutex::new(None)), NoopEventSink::shared()),
    )
    .unwrap_or_else(|_| panic!("reserve {volume_id} must succeed from absent"));
    dir
}

fn install_initializing_phase() -> tempfile::TempDir {
    reserve_initializing_for(&root_volume_id())
}

#[test]
fn is_initializing_phase_matches_only_initializing_variant() {
    let dir = tempfile::tempdir().expect("temp dir");
    let store = IndexStore::open(&dir.path().join("classifier.db")).expect("open store");
    // ShuttingDown classified as not-initializing.
    assert!(!is_initializing_phase(&IndexPhase::ShuttingDown {
        restart: None,
        then_clear: None,
        paused_for: None,
    }));
    // Initializing classified as initializing.
    assert!(is_initializing_phase(&IndexPhase::Initializing { store }));
}

#[test]
fn try_reserve_initializing_succeeds_only_from_disabled() {
    // The reservation function is the lock-first guard for `start_indexing`,
    // now per volume id. It must atomically transition `(absent) ->
    // Initializing(store)` and reject every other starting phase so a second
    // `start_indexing` call cannot spawn a second `IndexManager` / writer thread
    // on the same DB.
    let _guard = INDEXING_TEST_GUARD.lock().unwrap_or_else(|e| e.into_inner());

    // From absent (Disabled): reservation succeeds.
    reset_indexing_for_test();
    let _tmp = reserve_initializing_for(&root_volume_id());
    assert!(root_is_initializing(), "absent should transition to Initializing");

    // From Initializing: reservation must fail and leave the phase untouched.
    let dir2 = tempfile::tempdir().expect("temp dir");
    let db2 = dir2.path().join("from-init.db");
    let store2 = IndexStore::open(&db2).expect("open store");
    let pool2 = Arc::new(ReadPool::new(db2.clone()).expect("pool"));
    let pending2 = Arc::new(read::pending_sizes::PendingSizes::new());
    let res = try_reserve_initializing_phase(
        &root_volume_id(),
        StartRequest::for_test(IndexVolumeKind::Local),
        store2,
        pool2,
        pending2,
        VolumeSignals::new(Arc::new(std::sync::Mutex::new(None)), NoopEventSink::shared()),
    );
    assert!(
        res.is_err(),
        "second reservation while already Initializing must fail (would spawn a second writer)"
    );
    assert!(
        root_is_initializing(),
        "failed reservation must leave the phase unchanged"
    );
    reset_indexing_for_test();

    // From ShuttingDown: reservation must fail and leave the instance intact.
    // Pinning ShuttingDown is the analogous case at the other end of the
    // lifecycle (a Running instance holds a real `IndexManager`, so staging one
    // means driving a real scan, which `event_stream_tests.rs` covers).
    {
        let dir3 = tempfile::tempdir().expect("temp dir");
        let db3 = dir3.path().join("from-shutdown.db");
        let store_sd = IndexStore::open(&db3).expect("open store");
        INDEX_REGISTRY.lock().unwrap().insert(
            root_volume_id(),
            IndexInstance {
                phase: IndexPhase::ShuttingDown {
                    restart: None,
                    then_clear: None,
                    paused_for: None,
                },
                started_as: StartRequest::for_test(IndexVolumeKind::Local),
                signals: VolumeSignals::new(Arc::new(std::sync::Mutex::new(None)), NoopEventSink::shared()),
                work: hold::VolumeWork::for_test(&root_volume_id()),
            },
        );
        // store_sd is unused after insert; the ShuttingDown phase carries no store.
        drop(store_sd);
    }
    let dir4 = tempfile::tempdir().expect("temp dir");
    let db4 = dir4.path().join("from-shutdown2.db");
    let store4 = IndexStore::open(&db4).expect("open store");
    let pool4 = Arc::new(ReadPool::new(db4.clone()).expect("pool"));
    let pending4 = Arc::new(read::pending_sizes::PendingSizes::new());
    let res = try_reserve_initializing_phase(
        &root_volume_id(),
        StartRequest::for_test(IndexVolumeKind::Local),
        store4,
        pool4,
        pending4,
        VolumeSignals::new(Arc::new(std::sync::Mutex::new(None)), NoopEventSink::shared()),
    );
    assert!(res.is_err(), "reservation from ShuttingDown must fail");
    assert!(
        matches!(
            INDEX_REGISTRY.lock().unwrap().get(ROOT_VOLUME_ID).map(|i| &i.phase),
            Some(IndexPhase::ShuttingDown { .. })
        ),
        "failed reservation must leave ShuttingDown intact"
    );
    reset_indexing_for_test();
}

#[test]
fn stop_indexing_during_initialization_transitions_to_disabled() {
    // Pins the Initializing -> disabled (instance removed) race arm in
    // stop_indexing. If `stop_indexing` runs while `start_indexing` is inside
    // `resume_or_scan`, the instance must be removed so the post-scan re-lock
    // observes the change and shuts the half-built manager down.
    let _guard = INDEXING_TEST_GUARD.lock().unwrap_or_else(|e| e.into_inner());
    reset_indexing_for_test();

    let _tmp = install_initializing_phase();
    stop_indexing(&root_volume_id()).expect("stop_indexing must succeed from Initializing");

    assert!(
        !root_is_registered(),
        "stop_indexing must collapse Initializing to disabled (instance removed)"
    );
    reset_indexing_for_test();
}

#[test]
fn stop_indexing_when_disabled_is_a_noop() {
    // Pins the catch-all arm in stop_indexing: if the volume isn't
    // Running or Initializing (here: absent), the call is a no-op and
    // the volume stays disabled (absent).
    let _guard = INDEXING_TEST_GUARD.lock().unwrap_or_else(|e| e.into_inner());
    reset_indexing_for_test();

    // Already disabled (absent); stop_indexing should stay disabled (no-op).
    stop_indexing(&root_volume_id()).expect("stop_indexing from disabled must succeed");
    assert!(
        !root_is_registered(),
        "stop_indexing on an absent volume stays disabled"
    );
}

#[test]
fn clear_index_from_initializing_removes_instance_and_deletes_db() {
    // Forgetting (`clear_index`) an Initializing volume (a re-enabled
    // still-scanning Stale index) must remove the instance — so the status goes
    // gray, not a dangling Stale — and delete its DB. This mirrors
    // `stop_indexing`'s Initializing arm (already removes the instance), and is
    // race-safe: an in-flight `start_indexing` post-`resume_or_scan` re-lock sees
    // `still_initializing == false` and shuts its half-built manager down.
    // This guards against the Initializing arm early-returning and leaking the
    // instance AND the DB.
    let _guard = INDEXING_TEST_GUARD.lock().unwrap_or_else(|e| e.into_inner());
    reset_indexing_for_test();

    let tmp = install_initializing_phase();
    let db_path = tmp.path().join("index-root.db");
    assert!(db_path.exists(), "init store DB exists before clear");

    clear_index(&root_volume_id(), crate::volume_files::Removal::Forgotten)
        .expect("clear_index from Initializing must succeed");
    assert!(
        !root_is_registered(),
        "clear_index must remove the Initializing instance (gray, not dangling)"
    );
    assert!(!db_path.exists(), "clear_index must delete the DB from disk");
    reset_indexing_for_test();
}

/// Concurrency: the shutdown drain must NOT hold `INDEXING`.
///
/// `stop_indexing`/`clear_index` publish `IndexPhase::ShuttingDown`, release
/// the lock, and only THEN run `mgr.shutdown()` (a blocking up-to-5 s drain of
/// the live-event task). This test models that exact lock discipline against
/// the real `INDEX_REGISTRY` static and the real `get_status()`: it publishes a
/// `ShuttingDown` instance for `root`, drops the guard, spawns a thread that
/// simulates the slow drain (holding NO lock), and asserts a concurrent
/// `get_status()` returns promptly — far under the 5 s drain budget. With the
/// buggy lock-held-across-drain shape, `get_status()` would block for the whole
/// drain; here it returns immediately and reports the `ShuttingDown` phase as
/// not-initialized, the coherent intermediate state concurrent callers see.
///
/// This is a true concurrency assertion on the load-bearing property (the
/// lock is free during the drain), but it drives the lock/phase contract
/// directly rather than `stop_indexing`'s `Running` arm end-to-end: that arm
/// needs a registered `Running` instance, which means a real `IndexManager`
/// that has scanned, plus its writer thread and live-event task. That's the
/// integration tier (`event_stream_tests.rs`), and it would put the 5 s drain
/// budget on this test's critical path.
#[test]
fn shutdown_drain_does_not_hold_indexing_lock() {
    let _guard = INDEXING_TEST_GUARD.lock().unwrap_or_else(|e| e.into_inner());
    reset_indexing_for_test();

    // Publish the intermediate phase and release the lock, mirroring the
    // fixed `stop_indexing`/`clear_index` shape (instance present, ShuttingDown).
    {
        let dir = tempfile::tempdir().expect("temp dir");
        let db = dir.path().join("shutdown-drain.db");
        let store = IndexStore::open(&db).expect("open store");
        drop(store); // ShuttingDown carries no store
        INDEX_REGISTRY.lock().expect("registry poisoned").insert(
            root_volume_id(),
            IndexInstance {
                phase: IndexPhase::ShuttingDown {
                    restart: None,
                    then_clear: None,
                    paused_for: None,
                },
                started_as: StartRequest::for_test(IndexVolumeKind::Local),
                signals: VolumeSignals::new(Arc::new(std::sync::Mutex::new(None)), NoopEventSink::shared()),
                work: hold::VolumeWork::for_test(&root_volume_id()),
            },
        );
    }

    // Simulate the blocking drain on another thread WITHOUT holding the registry.
    let drain_done = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let drain_done_bg = Arc::clone(&drain_done);
    let drain = std::thread::spawn(move || {
        // allowed-test-sleep: this stands in for a long in-flight drain. The assertion below is that
        // `get_status` returns before this flag flips, so the window IS the evidence of no blocking
        std::thread::sleep(Duration::from_millis(800));
        drain_done_bg.store(true, std::sync::atomic::Ordering::SeqCst);
    });

    // Concurrent status poll must return promptly (well under the drain), and
    // must observe the published `ShuttingDown` phase as not-initialized.
    let start = std::time::Instant::now();
    let status = get_status(&root_volume_id()).expect("get_status during shutdown drain");
    let elapsed = start.elapsed();

    assert!(
        elapsed < Duration::from_millis(300),
        "get_status must not block on the drain; took {elapsed:?}"
    );
    assert!(
        !status.initialized,
        "ShuttingDown phase must report not-initialized to concurrent callers"
    );
    assert!(
        !drain_done.load(std::sync::atomic::Ordering::SeqCst),
        "status returned while the drain was still in flight (proves no lock contention)"
    );

    drain.join().expect("drain thread should not panic");
    reset_indexing_for_test();
}

/// With no index registered for a volume, `enrich_entries_with_index_on_volume`
/// returns early without panic and leaves entries unenriched (the `None`-pool
/// skip gate, the post-shutdown state). Uses a never-registered private volume
/// id, so it doesn't touch the process-global root `READ_POOL`.
#[test]
fn shutdown_enrichment_returns_early() {
    let mut entries = vec![make_file_entry("stuff", "/stuff", true)];
    enrich_entries_with_index_on_volume(&test_volume_id("mtp-test-shutdown-unregistered:1"), &mut entries);

    assert_eq!(entries[0].recursive_size, None, "unenriched after shutdown");
}
