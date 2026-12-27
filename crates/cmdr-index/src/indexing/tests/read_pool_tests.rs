//! The `ReadPool` under test: connection reuse, generation invalidation, alternating volumes,
//! cross-thread reads, and enrichment reading through it while the lifecycle lock is held.

use super::integration_tests::{make_file_entry, on_root};
use super::lifecycle_phase_tests::INDEXING_TEST_GUARD;
use crate::ReadPool;
use crate::indexing::read::enrichment::enrich_entries_with_index_on_volume;
use crate::indexing::stress_test_helpers::TestInstanceGuard;
use crate::indexing::*;
use cmdr_fs::volume::root_volume_id;
use lifecycle::state::INDEX_REGISTRY;
use read::enrichment::{READ_POOL_TEST_MUTEX, THREAD_CONNS};
use rusqlite::Connection;
use std::path::PathBuf;
use std::sync::Arc;
use store::{EntryRow, IndexStore, ROOT_ID};

// ── ReadPool and contention tests ────────────────────────────────

/// Helper: populate a temp DB with a small tree and aggregates for ReadPool tests.
/// Returns (db_path, TempDir). The TempDir must be kept alive to prevent cleanup.
pub(super) fn setup_db_for_pool() -> (PathBuf, tempfile::TempDir) {
    let dir = tempfile::tempdir().expect("create temp dir");
    let db_path = dir.path().join("pool-test.db");
    let _store = IndexStore::open(&db_path).expect("open store");
    let conn = IndexStore::open_write_connection(&db_path).expect("write conn");
    let entries = vec![
        EntryRow {
            id: 2,
            parent_id: ROOT_ID,
            name: "projects".into(),
            is_directory: true,
            is_symlink: false,
            logical_size: None,
            physical_size: None,
            modified_at: None,
            inode: None,
            tags: Vec::new(),
        },
        EntryRow {
            id: 3,
            parent_id: 2,
            name: "file.txt".into(),
            is_directory: false,
            is_symlink: false,
            logical_size: Some(42),
            physical_size: Some(42),
            modified_at: None,
            inode: None,
            tags: Vec::new(),
        },
    ];
    IndexStore::insert_entries_v2_batch(&conn, &entries).expect("insert");
    aggregator::compute_all_aggregates(&conn).expect("aggregates");
    (db_path, dir)
}

/// Key regression test: enrichment succeeds even while the lifecycle lock is
/// held. Before the ReadPool fix, `enrich_entries_with_index` used `try_lock()`
/// on the lifecycle mutex and silently skipped when the lock was held. With the
/// registry, the lifecycle lock is `INDEX_REGISTRY`; enrichment must still read
/// via the `ReadPool` without contending on it.
#[test]
fn enrichment_under_contention() {
    // Uses the ROOT volume's read pool deliberately: the point is that a pool
    // installed for a volume is readable while `INDEX_REGISTRY` is held by someone
    // else. Hold `INDEXING_TEST_GUARD` too, so a concurrent `reset_indexing_for_test`
    // (the IndexPhase tests, which withdraw the root pool under this same guard)
    // can't wipe the pool mid-read.
    let _reg_guard = INDEXING_TEST_GUARD.lock().unwrap_or_else(|e| e.into_inner());
    let _pool_guard = READ_POOL_TEST_MUTEX.lock().unwrap();
    let (db_path, _dir) = setup_db_for_pool();
    let pool = Arc::new(ReadPool::new(db_path).expect("create pool"));

    // Install the pool so `enrich_entries_with_index` can find it. An installed
    // pool IS the skip-vs-route gate signal, so no registry entry is needed here.
    read::enrichment::install_read_pool(&root_volume_id(), Arc::clone(&pool));

    // Hold INDEX_REGISTRY.lock() on a background thread. It signals once the lock is actually held,
    // then blocks until this thread releases it, so the enrichment below is guaranteed to run while
    // the lock is contended. Channels replace the old "sleep 2 s holding, sleep 50 ms to catch up"
    // pair, which only made the overlap probable.
    let (acquired_tx, acquired_rx) = std::sync::mpsc::channel::<()>();
    let (release_tx, release_rx) = std::sync::mpsc::channel::<()>();
    let lock_handle = std::thread::spawn(move || {
        let guard = INDEX_REGISTRY.lock().unwrap();
        acquired_tx.send(()).unwrap();
        release_rx.recv().unwrap();
        drop(guard);
    });

    // Wait for the lock to be held before enriching.
    acquired_rx.recv().unwrap();

    // Enrich on this thread; must succeed despite INDEX_REGISTRY being locked
    let mut entries = vec![make_file_entry("projects", &on_root("projects"), true)];
    enrich_entries_with_index_on_volume(&root_volume_id(), &mut entries);

    release_tx.send(()).unwrap();

    assert_eq!(
        entries[0].recursive_size,
        Some(42),
        "enrichment should work under contention"
    );
    assert_eq!(entries[0].recursive_file_count, Some(1));

    lock_handle.join().unwrap();

    // Clean up the shared root handle
    read::enrichment::uninstall_read_pool(&root_volume_id());
}

/// The same contention guarantee for a NON-root volume, which is where it used to
/// be missing: a non-root pool was resolved by locking `INDEX_REGISTRY`, so any
/// listing on an SMB/MTP/external volume parked behind whatever held the lifecycle
/// lock — a 5 s shutdown drain, a `force_scan`. Reads now resolve out of the
/// volume-keyed read-handle table, which lifecycle only ever writes to.
///
/// Pre-fix this test does not fail, it HANGS: the enrichment below blocks until the
/// background thread releases the registry.
#[test]
fn enrichment_under_contention_non_root() {
    let _reg_guard = INDEXING_TEST_GUARD.lock().unwrap_or_else(|e| e.into_inner());
    let (db_path, _dir) = setup_db_for_pool();
    // An `mtp-` id maps plain `/absolute` paths identically on the read side, and
    // the guard installs this volume's pool + tracker (and withdraws them on drop).
    let instance = TestInstanceGuard::register_identity_paths("enrich-contention", &db_path);

    // Hold `INDEX_REGISTRY` on a background thread for the whole enrichment.
    let (acquired_tx, acquired_rx) = std::sync::mpsc::channel::<()>();
    let (release_tx, release_rx) = std::sync::mpsc::channel::<()>();
    let lock_handle = std::thread::spawn(move || {
        let guard = INDEX_REGISTRY.lock().unwrap();
        acquired_tx.send(()).unwrap();
        release_rx.recv().unwrap();
        drop(guard);
    });
    acquired_rx.recv().unwrap();

    let mut entries = vec![make_file_entry("projects", "/projects", true)];
    enrich_entries_with_index_on_volume(&instance.volume_id, &mut entries);

    release_tx.send(()).unwrap();
    lock_handle.join().unwrap();

    assert_eq!(
        entries[0].recursive_size,
        Some(42),
        "a non-root listing must enrich while the lifecycle lock is held"
    );
    assert_eq!(entries[0].recursive_file_count, Some(1));
}

/// Thread-local connection reuse: calling `with_conn` twice from the same
/// thread should reuse the cached connection (same raw pointer).
#[test]
fn read_pool_connection_reuse() {
    let (db_path, _dir) = setup_db_for_pool();
    let pool = ReadPool::new(db_path).expect("create pool");

    let ptr1 = pool
        .with_conn(|conn| conn as *const Connection as usize)
        .expect("first call");
    let ptr2 = pool
        .with_conn(|conn| conn as *const Connection as usize)
        .expect("second call");

    assert_eq!(ptr1, ptr2, "same thread should reuse the cached connection");
}

/// After `invalidate()`, the next `with_conn` opens a fresh connection.
#[test]
fn read_pool_generation_invalidation() {
    let (db_path, _dir) = setup_db_for_pool();
    let pool = ReadPool::new(db_path.clone()).expect("create pool");

    // Warm up the thread-local connection. Its generation is whatever this pool
    // was issued (each pool starts past every generation ever handed out), so the
    // assertions below are relative to it rather than to a literal.
    pool.with_conn(|_| ()).expect("before invalidation");

    let gen_before = THREAD_CONNS
        .with(|cell| cell.borrow().generation_for(&db_path))
        .expect("the warm-up cached a connection");

    pool.invalidate();

    // After invalidation the pool's generation has moved on while the cached
    // thread-local still holds the old one. The next with_conn must detect the
    // mismatch and reopen.
    pool.with_conn(|_| ()).expect("after invalidation");

    let gen_after = THREAD_CONNS.with(|cell| cell.borrow().generation_for(&db_path));
    assert_eq!(
        gen_after,
        Some(gen_before + 1),
        "invalidation should force a new connection with bumped generation"
    );
    assert_eq!(
        THREAD_CONNS.with(|cell| cell.borrow().len()),
        1,
        "the invalidated connection must not linger beside the fresh one"
    );
}

/// A pool over a database that was DELETED and recreated must never answer from
/// the old one.
///
/// The thread-local cache is keyed by `(db_path, generation)`, so a second pool
/// starting at a fixed generation would hit the first pool's cached connection —
/// which is still open on the unlinked inode and still answers, with the old
/// index's contents. Reachable two ways: "Forget this drive" followed by turning
/// indexing back on, and a search's walk evicting an index whose coverage claims
/// this build refuses (`docs/specs/unindexed-search-plan.md` Decision 17).
#[test]
fn read_pool_over_a_recreated_database_never_serves_the_old_one() {
    let _serialized = READ_POOL_TEST_MUTEX.lock().unwrap_or_else(|e| e.into_inner());
    let (db_path, _dir) = setup_db_for_pool();
    let first = ReadPool::new(db_path.clone()).expect("create pool");
    // Warm this thread's connection against the original file.
    let rows_before = first
        .with_conn(|conn| IndexStore::get_entry_count(conn).unwrap_or(0))
        .expect("read the original");
    assert!(rows_before > 1, "test setup: the original index holds rows");

    // The file goes, and a fresh one takes its place. On POSIX an unlink under the
    // cached connection, so the generation key alone has to keep it from answering.
    // Windows refuses to unlink a file a handle holds (os error 32), so there the old
    // inode can't outlive its name: it goes the product's way, closing the cached
    // connections first.
    #[cfg(unix)]
    std::fs::remove_file(&db_path).expect("delete the database");
    #[cfg(not(unix))]
    cmdr_fs::sqlite_util::delete_database(&db_path).expect("delete the database");
    drop(IndexStore::open(&db_path).expect("recreate the database"));

    let second = ReadPool::new(db_path.clone()).expect("create the successor pool");
    let rows_after = second
        .with_conn(|conn| IndexStore::get_entry_count(conn).unwrap_or(0))
        .expect("read the replacement");
    assert_eq!(
        rows_after, 1,
        "the successor pool must read the NEW database (just its ROOT sentinel), not the deleted one"
    );
}

/// The thrash regression, at the `ReadPool` level: a thread alternating between
/// two volumes' indexes (left pane on the boot disk, right pane on a NAS share)
/// must open each DB exactly once. A single-slot thread-local reopened on every
/// alternation, re-running the pragmas and the collation registration and
/// discarding the connection's whole `prepare_cached` statement cache.
#[test]
fn read_pool_alternating_volumes_does_not_reopen() {
    let (left_path, _left_dir) = setup_db_for_pool();
    let (right_path, _right_dir) = setup_db_for_pool();
    let left = ReadPool::new(left_path.clone()).expect("left pool");
    let right = ReadPool::new(right_path.clone()).expect("right pool");

    // `ReadPool::new` validates the DB is openable, so count from here.
    let left_before = cmdr_fs::sqlite_util::open_count_for(&left_path);
    let right_before = cmdr_fs::sqlite_util::open_count_for(&right_path);

    for _ in 0..25 {
        left.with_conn(|_| ()).expect("left read");
        right.with_conn(|_| ()).expect("right read");
    }

    assert_eq!(
        cmdr_fs::sqlite_util::open_count_for(&left_path) - left_before,
        1,
        "alternating panes must open the left volume's index once"
    );
    assert_eq!(
        cmdr_fs::sqlite_util::open_count_for(&right_path) - right_before,
        1,
        "alternating panes must open the right volume's index once"
    );
}

/// Multiple threads can call `with_conn` concurrently without errors.
#[test]
fn read_pool_cross_thread_reads() {
    let (db_path, _dir) = setup_db_for_pool();
    let pool = Arc::new(ReadPool::new(db_path).expect("create pool"));

    let handles: Vec<_> = (0..8)
        .map(|_| {
            let p = Arc::clone(&pool);
            std::thread::spawn(move || {
                p.with_conn(|conn| {
                    let stats = IndexStore::get_dir_stats_by_id(conn, 2).expect("query");
                    assert!(stats.is_some(), "each thread should read the data");
                    assert_eq!(stats.unwrap().recursive_logical_size, 42);
                })
                .expect("with_conn should succeed");
            })
        })
        .collect();

    for h in handles {
        h.join().expect("thread should not panic");
    }
}
