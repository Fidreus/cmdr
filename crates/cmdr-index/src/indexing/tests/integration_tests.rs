//! End-to-end integration tests for the indexing subsystem.
//!
//! Exercises the read path (scan -> aggregate -> enrich -> watcher update ->
//! re-enrich, fast path / fallback / root-level enrichment) and what a pane reads
//! mid-scan or while sizes are pending. Tests use temp dirs and real SQLite. The
//! `ReadPool` has `read_pool_tests.rs`, turning the index on and off has
//! `lifecycle_phase_tests.rs`.

use super::read_pool_tests::setup_db_for_pool;
use crate::NoopEventSink;
use crate::indexing::stress_test_helpers::TestInstanceGuard;
use crate::indexing::*;
use cmdr_fs::entry::FileEntry;
use cmdr_fs::testing::test_volume_id;
use cmdr_fs::volume::root_volume_id;
use read::enrichment::{enrich_via_individual_paths_on, enrich_via_parent_id_on};
use rusqlite::Connection;
use std::time::Duration;
use store::{DirStatsById, EntryRow, IndexStore, ROOT_ID};

/// Helper: open a temp store and write connection for testing.
fn open_temp_store() -> (IndexStore, Connection, tempfile::TempDir) {
    let dir = tempfile::tempdir().expect("create temp dir");
    let db_path = dir.path().join("test-index.db");
    let store = IndexStore::open(&db_path).expect("open store");
    let conn = IndexStore::open_write_connection(&db_path).expect("open write conn");
    (store, conn, dir)
}

/// Helper: create a FileEntry for testing enrichment.
/// `rel` on the boot volume, as a pane on `root` spells it: `/rel` here, `C:/rel` on Windows,
/// where a POSIX `/rel` lies off the boot volume and routes nowhere.
pub(super) fn on_root(rel: &str) -> String {
    format!("{}{rel}", cmdr_fs::mount_layout::boot_volume_root())
}

pub(super) fn make_file_entry(name: &str, path: &str, is_directory: bool) -> FileEntry {
    FileEntry {
        size: if is_directory { None } else { Some(100) },
        permissions: 0o755,
        ..FileEntry::test_row(name, path, is_directory, false)
    }
}

/// End-to-end test: insert entries, compute aggregates, enrich FileEntry objects, verify stats.
#[test]
fn enrich_entries_via_parent_id_end_to_end() {
    let (store, conn, _dir) = open_temp_store();

    // Build a tree:
    //   / (ROOT_ID=1)
    //   /projects (dir, id=2)
    //   /projects/alpha (dir, id=3)
    //   /projects/alpha/file1.txt (100 bytes, id=4)
    //   /projects/alpha/file2.txt (200 bytes, id=5)
    //   /projects/beta (dir, id=6)
    //   /projects/beta/file3.txt (300 bytes, id=7)
    //   /projects/readme.txt (file, 50 bytes, id=8)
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
            name: "alpha".into(),
            is_directory: true,
            is_symlink: false,
            logical_size: None,
            physical_size: None,
            modified_at: None,
            inode: None,
            tags: Vec::new(),
        },
        EntryRow {
            id: 4,
            parent_id: 3,
            name: "file1.txt".into(),
            is_directory: false,
            is_symlink: false,
            logical_size: Some(100),
            physical_size: Some(100),
            modified_at: None,
            inode: None,
            tags: Vec::new(),
        },
        EntryRow {
            id: 5,
            parent_id: 3,
            name: "file2.txt".into(),
            is_directory: false,
            is_symlink: false,
            logical_size: Some(200),
            physical_size: Some(200),
            modified_at: None,
            inode: None,
            tags: Vec::new(),
        },
        EntryRow {
            id: 6,
            parent_id: 2,
            name: "beta".into(),
            is_directory: true,
            is_symlink: false,
            logical_size: None,
            physical_size: None,
            modified_at: None,
            inode: None,
            tags: Vec::new(),
        },
        EntryRow {
            id: 7,
            parent_id: 6,
            name: "file3.txt".into(),
            is_directory: false,
            is_symlink: false,
            logical_size: Some(300),
            physical_size: Some(300),
            modified_at: None,
            inode: None,
            tags: Vec::new(),
        },
        EntryRow {
            id: 8,
            parent_id: 2,
            name: "readme.txt".into(),
            is_directory: false,
            is_symlink: false,
            logical_size: Some(50),
            physical_size: Some(50),
            modified_at: None,
            inode: None,
            tags: Vec::new(),
        },
    ];
    IndexStore::insert_entries_v2_batch(&conn, &entries).expect("insert entries");

    // Compute aggregates
    aggregator::compute_all_aggregates(&conn).expect("compute aggregates");

    // Verify aggregates were computed correctly
    let alpha_stats = IndexStore::get_dir_stats_by_id(&conn, 3).expect("get alpha stats");
    assert!(alpha_stats.is_some(), "alpha should have dir_stats");
    let alpha = alpha_stats.unwrap();
    assert_eq!(alpha.recursive_logical_size, 300, "alpha: 100+200=300");
    assert_eq!(alpha.recursive_file_count, 2, "alpha: 2 files");
    assert_eq!(alpha.recursive_dir_count, 0, "alpha: 0 subdirs");

    let beta_stats = IndexStore::get_dir_stats_by_id(&conn, 6).expect("get beta stats");
    assert!(beta_stats.is_some(), "beta should have dir_stats");
    let beta = beta_stats.unwrap();
    assert_eq!(beta.recursive_logical_size, 300, "beta: 300");
    assert_eq!(beta.recursive_file_count, 1, "beta: 1 file");
    assert_eq!(beta.recursive_dir_count, 0, "beta: 0 subdirs");

    let projects_stats = IndexStore::get_dir_stats_by_id(&conn, 2).expect("get projects stats");
    assert!(projects_stats.is_some(), "projects should have dir_stats");
    let proj = projects_stats.unwrap();
    assert_eq!(proj.recursive_logical_size, 650, "projects: 100+200+300+50=650");
    assert_eq!(
        proj.recursive_file_count, 4,
        "projects: 4 files (file1, file2, file3, readme)"
    );
    assert_eq!(proj.recursive_dir_count, 2, "projects: 2 subdirs (alpha, beta)");

    // Now test enrichment: simulate a listing of /projects children
    let mut file_entries = vec![
        make_file_entry("alpha", "/projects/alpha", true),
        make_file_entry("beta", "/projects/beta", true),
        make_file_entry("readme.txt", "/projects/readme.txt", false),
    ];

    // Use the integer-keyed fast path
    let result = enrich_via_parent_id_on(&mut file_entries, store.read_conn(), "/projects", 1);
    assert!(result.is_ok(), "enrich_via_parent_id should succeed: {result:?}");

    // Verify enrichment results
    let alpha_entry = &file_entries[0];
    assert_eq!(alpha_entry.recursive_size, Some(300));
    assert_eq!(alpha_entry.recursive_file_count, Some(2));
    assert_eq!(alpha_entry.recursive_dir_count, Some(0));

    let beta_entry = &file_entries[1];
    assert_eq!(beta_entry.recursive_size, Some(300));
    assert_eq!(beta_entry.recursive_file_count, Some(1));
    assert_eq!(beta_entry.recursive_dir_count, Some(0));

    // Non-directory entries should be unaffected
    let readme_entry = &file_entries[2];
    assert_eq!(readme_entry.recursive_size, None);
}

/// Test enrichment fallback for individual path resolution.
#[test]
fn enrich_entries_fallback_individual_paths() {
    let (store, conn, _dir) = open_temp_store();

    // Simple tree: /docs (dir) with one file
    let entries = vec![
        EntryRow {
            id: 2,
            parent_id: ROOT_ID,
            name: "docs".into(),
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
            name: "guide.md".into(),
            is_directory: false,
            is_symlink: false,
            logical_size: Some(500),
            physical_size: Some(500),
            modified_at: None,
            inode: None,
            tags: Vec::new(),
        },
    ];
    IndexStore::insert_entries_v2_batch(&conn, &entries).expect("insert");
    aggregator::compute_all_aggregates(&conn).expect("aggregates");

    let mut file_entries = vec![make_file_entry("docs", &on_root("docs"), true)];

    // Use the individual path fallback
    enrich_via_individual_paths_on(&root_volume_id(), &mut file_entries, store.read_conn(), 1);

    let docs = &file_entries[0];
    assert_eq!(docs.recursive_size, Some(500));
    assert_eq!(docs.recursive_file_count, Some(1));
    assert_eq!(docs.recursive_dir_count, Some(0));
}

/// Test that enrichment handles empty directory listing.
#[test]
fn enrich_entries_empty_list() {
    let (store, _conn, _dir) = open_temp_store();
    let mut entries: Vec<FileEntry> = Vec::new();
    enrich_via_individual_paths_on(&root_volume_id(), &mut entries, store.read_conn(), 1);
}

/// Test that enrichment handles entries with no matching index data.
#[test]
fn enrich_entries_no_matching_index() {
    let (store, _conn, _dir) = open_temp_store();
    let mut entries = vec![make_file_entry("nonexistent", "/nonexistent", true)];
    enrich_via_individual_paths_on(&root_volume_id(), &mut entries, store.read_conn(), 1);
    assert_eq!(entries[0].recursive_size, None, "unindexed dir should remain None");
}

/// Test that `list_child_dir_ids_and_names` returns only directories.
#[test]
fn list_child_dir_ids_and_names_filters_files() {
    let (_store, conn, _dir) = open_temp_store();

    let entries = vec![
        EntryRow {
            id: 2,
            parent_id: ROOT_ID,
            name: "dir_a".into(),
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
            parent_id: ROOT_ID,
            name: "dir_b".into(),
            is_directory: true,
            is_symlink: false,
            logical_size: None,
            physical_size: None,
            modified_at: None,
            inode: None,
            tags: Vec::new(),
        },
        EntryRow {
            id: 4,
            parent_id: ROOT_ID,
            name: "file.txt".into(),
            is_directory: false,
            is_symlink: false,
            logical_size: Some(10),
            physical_size: Some(10),
            modified_at: None,
            inode: None,
            tags: Vec::new(),
        },
    ];
    IndexStore::insert_entries_v2_batch(&conn, &entries).expect("insert");

    let child_dirs = IndexStore::list_child_dir_ids_and_names(&conn, ROOT_ID).expect("list");
    assert_eq!(child_dirs.len(), 2, "should only return directories, not files");

    let names: std::collections::HashSet<&str> = child_dirs.iter().map(|(_, n)| n.as_str()).collect();
    assert!(names.contains("dir_a"));
    assert!(names.contains("dir_b"));
}

/// End-to-end: scan -> aggregate -> enrich -> simulate watcher event -> re-enrich -> verify.
#[test]
fn end_to_end_scan_enrich_watcher_update() {
    let (store, conn, _dir) = open_temp_store();

    // Phase 1: Initial scan
    let entries = vec![
        EntryRow {
            id: 2,
            parent_id: ROOT_ID,
            name: "home".into(),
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
            name: "user".into(),
            is_directory: true,
            is_symlink: false,
            logical_size: None,
            physical_size: None,
            modified_at: None,
            inode: None,
            tags: Vec::new(),
        },
        EntryRow {
            id: 4,
            parent_id: 3,
            name: "doc.txt".into(),
            is_directory: false,
            is_symlink: false,
            logical_size: Some(1000),
            physical_size: Some(1000),
            modified_at: None,
            inode: None,
            tags: Vec::new(),
        },
    ];
    IndexStore::insert_entries_v2_batch(&conn, &entries).expect("insert");
    aggregator::compute_all_aggregates(&conn).expect("aggregates");

    // Verify initial aggregates
    let home_stats = IndexStore::get_dir_stats_by_id(&conn, 2).unwrap().unwrap();
    assert_eq!(home_stats.recursive_logical_size, 1000);
    assert_eq!(home_stats.recursive_file_count, 1);
    assert_eq!(home_stats.recursive_dir_count, 1);

    // Phase 2: Enrich a listing of /home children
    let mut listing = vec![make_file_entry("user", "/home/user", true)];
    let result = enrich_via_parent_id_on(&mut listing, store.read_conn(), "/home", 1);
    assert!(result.is_ok());
    assert_eq!(listing[0].recursive_size, Some(1000));
    assert_eq!(listing[0].recursive_file_count, Some(1));
    assert_eq!(listing[0].recursive_dir_count, Some(0));

    // Phase 3: Simulate a watcher event (new file added via reconciler)
    IndexStore::insert_entry_v2(&conn, 3, "notes.txt", false, false, Some(500), Some(500), None, None)
        .expect("insert new file");

    // Simulate delta propagation (as the writer would do)
    let updated_user = DirStatsById {
        entry_id: 3,
        recursive_logical_size: 1500,
        recursive_physical_size: 1500,
        recursive_file_count: 2,
        recursive_dir_count: 0,
        recursive_has_symlinks: false,
        min_subtree_epoch: 0,
    };
    IndexStore::upsert_dir_stats_by_id(&conn, &[updated_user]).expect("update user stats");

    let updated_home = DirStatsById {
        entry_id: 2,
        recursive_logical_size: 1500,
        recursive_physical_size: 1500,
        recursive_file_count: 2,
        recursive_dir_count: 1,
        recursive_has_symlinks: false,
        min_subtree_epoch: 0,
    };
    IndexStore::upsert_dir_stats_by_id(&conn, &[updated_home]).expect("update home stats");

    // Phase 4: Re-enrich after watcher event
    let mut listing2 = vec![make_file_entry("user", "/home/user", true)];
    let result2 = enrich_via_parent_id_on(&mut listing2, store.read_conn(), "/home", 1);
    assert!(result2.is_ok());
    assert_eq!(listing2[0].recursive_size, Some(1500), "should reflect new file");
    assert_eq!(listing2[0].recursive_file_count, Some(2));

    // Phase 5: Verify integer-keyed lookup works
    let user_id = store::resolve_path(&conn, "/home/user").unwrap().unwrap();
    let user_stats = IndexStore::get_dir_stats_by_id(&conn, user_id).unwrap();
    assert!(user_stats.is_some());
    let user = user_stats.unwrap();
    assert_eq!(user.recursive_logical_size, 1500);
}

/// Test enrichment of entries at the root level (parent = /).
#[test]
fn enrich_entries_at_root_level() {
    let (store, conn, _dir) = open_temp_store();

    let entries = vec![
        EntryRow {
            id: 2,
            parent_id: ROOT_ID,
            name: "Applications".into(),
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
            name: "app.exe".into(),
            is_directory: false,
            is_symlink: false,
            logical_size: Some(5000),
            physical_size: Some(5000),
            modified_at: None,
            inode: None,
            tags: Vec::new(),
        },
        EntryRow {
            id: 4,
            parent_id: ROOT_ID,
            name: "Users".into(),
            is_directory: true,
            is_symlink: false,
            logical_size: None,
            physical_size: None,
            modified_at: None,
            inode: None,
            tags: Vec::new(),
        },
        EntryRow {
            id: 5,
            parent_id: 4,
            name: "someone".into(),
            is_directory: true,
            is_symlink: false,
            logical_size: None,
            physical_size: None,
            modified_at: None,
            inode: None,
            tags: Vec::new(),
        },
    ];
    IndexStore::insert_entries_v2_batch(&conn, &entries).expect("insert");
    aggregator::compute_all_aggregates(&conn).expect("aggregates");

    // Listing at /: children are /Applications and /Users
    let mut listing = vec![
        make_file_entry("Applications", "/Applications", true),
        make_file_entry("Users", "/Users", true),
    ];

    let result = enrich_via_parent_id_on(&mut listing, store.read_conn(), "/", 1);
    assert!(result.is_ok());

    assert_eq!(listing[0].recursive_size, Some(5000));
    assert_eq!(listing[0].recursive_file_count, Some(1));

    assert_eq!(listing[1].recursive_size, Some(0));
    assert_eq!(listing[1].recursive_dir_count, Some(1));
}

/// Mid-scan, enrichment reads the partial `dir_stats` rows: a top-level dir's
/// `recursive_size` is non-null and grows across batches, all BEFORE any
/// `ComputeAllAggregates` lands. This pins the read path end of the feature —
/// the writer-side partial pass plus the on-disk rows it commits are visible
/// to `enrich_entries_with_index` while the scan is still in flight.
///
/// Deterministic by construction: each `flush_blocking` is a barrier, so this
/// simulates a mid-scan prefix without racing a live scanner thread. Enrichment
/// runs through `enrich_via_parent_id_on` on a fresh read connection (the same
/// integer-keyed path `enrich_entries_with_index` delegates to), so the test
/// reads the committed `dir_stats` directly without touching the process-global
/// `READ_POOL` — the shared global that made this test flake under `cargo test`.
#[test]
fn partial_aggregation_is_visible_to_enrichment_mid_scan() {
    let dir = tempfile::tempdir().expect("create temp dir");
    let db_path = dir.path().join("partial-enrich.db");
    let _store = IndexStore::open(&db_path).expect("open store");
    let writer = writer::IndexWriter::spawn(&db_path, NoopEventSink::shared()).expect("spawn writer");

    // Enrich `entries` against a fresh read connection, exactly as the read path
    // does after a `flush_blocking` barrier commits the writer's partial pass.
    let enrich = |entries: &mut [FileEntry]| {
        let conn = IndexStore::open_read_connection(&db_path).expect("open read conn");
        let current_epoch = IndexStore::read_current_epoch(&conn).unwrap_or(1);
        enrich_via_parent_id_on(entries, &conn, "/", current_epoch).expect("enrich");
    };

    // Top-level dir /big (id=10, depth 1 — within the partial pass's depth cap).
    let big = EntryRow {
        id: 10,
        parent_id: ROOT_ID,
        name: "big".into(),
        is_directory: true,
        is_symlink: false,
        logical_size: None,
        physical_size: None,
        modified_at: None,
        inode: None,
        tags: Vec::new(),
    };

    // Batch 1: the dir plus one 100-byte file directly under it.
    let batch1 = vec![
        big.clone(),
        EntryRow {
            id: 11,
            parent_id: 10,
            name: "f1.dat".into(),
            is_directory: false,
            is_symlink: false,
            logical_size: Some(100),
            physical_size: Some(100),
            modified_at: None,
            inode: None,
            tags: Vec::new(),
        },
    ];
    writer.send(writer::WriteMessage::InsertEntriesV2(batch1)).unwrap();
    writer
        .send(writer::WriteMessage::ComputePartialAggregates {
            hot_paths: vec![],
            source: writer::AggSource::Maps,
        })
        .unwrap();
    writer.flush_blocking().unwrap();

    // Enrich a /big FileEntry: a partial pass has run, so recursive_size is
    // non-null and reflects batch-1 contents only.
    let mut entries = vec![make_file_entry("big", "/big", true)];
    enrich(&mut entries);
    assert_eq!(
        entries[0].recursive_size,
        Some(100),
        "after batch 1's partial pass, /big should show a non-null partial size"
    );

    // Batch 2: a second 50-byte file under /big. After its partial pass, the
    // size grows — still before any ComputeAllAggregates.
    let batch2 = vec![EntryRow {
        id: 12,
        parent_id: 10,
        name: "f2.dat".into(),
        is_directory: false,
        is_symlink: false,
        logical_size: Some(50),
        physical_size: Some(50),
        modified_at: None,
        inode: None,
        tags: Vec::new(),
    }];
    writer.send(writer::WriteMessage::InsertEntriesV2(batch2)).unwrap();
    writer
        .send(writer::WriteMessage::ComputePartialAggregates {
            hot_paths: vec![],
            source: writer::AggSource::Maps,
        })
        .unwrap();
    writer.flush_blocking().unwrap();

    let mut entries = vec![make_file_entry("big", "/big", true)];
    enrich(&mut entries);
    assert_eq!(
        entries[0].recursive_size,
        Some(150),
        "after batch 2's partial pass, /big's partial size should grow to 100 + 50"
    );

    writer.shutdown();
}

/// Teeth for `partial_aggregation_is_visible_to_enrichment_mid_scan`: with the
/// partial-agg sends removed, no `dir_stats` rows exist mid-scan, so
/// enrichment leaves `recursive_size` null. This proves the assertions above
/// fail without the feature under test — they aren't vacuously green.
#[test]
fn enrichment_sees_no_partial_size_without_a_partial_pass() {
    let dir = tempfile::tempdir().expect("create temp dir");
    let db_path = dir.path().join("partial-enrich-teeth.db");
    let _store = IndexStore::open(&db_path).expect("open store");
    let writer = writer::IndexWriter::spawn(&db_path, NoopEventSink::shared()).expect("spawn writer");

    let batch = vec![
        EntryRow {
            id: 10,
            parent_id: ROOT_ID,
            name: "big".into(),
            is_directory: true,
            is_symlink: false,
            logical_size: None,
            physical_size: None,
            modified_at: None,
            inode: None,
            tags: Vec::new(),
        },
        EntryRow {
            id: 11,
            parent_id: 10,
            name: "f1.dat".into(),
            is_directory: false,
            is_symlink: false,
            logical_size: Some(100),
            physical_size: Some(100),
            modified_at: None,
            inode: None,
            tags: Vec::new(),
        },
    ];
    // Insert and flush, but send NO ComputePartialAggregates.
    writer.send(writer::WriteMessage::InsertEntriesV2(batch)).unwrap();
    writer.flush_blocking().unwrap();

    // Enrich against a fresh read connection (the same integer-keyed path the read
    // side uses), no process-global `READ_POOL` involved.
    let conn = IndexStore::open_read_connection(&db_path).expect("open read conn");
    let current_epoch = IndexStore::read_current_epoch(&conn).unwrap_or(1);
    let mut entries = vec![make_file_entry("big", "/big", true)];
    enrich_via_parent_id_on(&mut entries, &conn, "/", current_epoch).expect("enrich");
    assert_eq!(
        entries[0].recursive_size, None,
        "without a partial pass, no dir_stats row exists, so enrichment finds no size"
    );

    writer.shutdown();
}

/// `get_dir_stats` reflects the in-memory pending-size tracker: a directory
/// with unprocessed writes in flight comes back `recursive_size_pending`,
/// and clears once the tracker is reset (writer drained).
#[test]
fn dir_stats_carry_pending_flag() {
    // A private per-volume instance (identity path mapping) routes BOTH the read
    // pool and the pending tracker per-volume, so this is immune to a foreign root
    // writer clearing the process-global root `PENDING_SIZES` mid-assertion (the
    // isolation flake that used to poison the shared test mutex and cascade).
    let (db_path, _dir) = setup_db_for_pool();
    let instance = TestInstanceGuard::register_identity_paths("dir-stats-pending", &db_path);
    let vid = instance.volume_id.as_str();

    // Nothing marked yet: not pending.
    let before = read::queries::get_dir_stats_on_volume(&test_volume_id(vid), "/projects")
        .expect("get_dir_stats")
        .expect("dir indexed");
    assert!(!before.recursive_size_pending, "no pending work => flag false");

    // A descendant change marks /projects (and its ancestors) as pending, but a
    // fresh update is a blip until it has run for two seconds.
    instance.tracker.mark("/projects/file.txt");
    let young = read::queries::get_dir_stats_on_volume(&test_volume_id(vid), "/projects")
        .expect("get_dir_stats")
        .expect("dir indexed");
    assert!(!young.recursive_size_pending, "a fresh update doesn't show yet");
    let shows_in = young
        .recursive_size_pending_changes_in
        .expect("it says when it will show");
    assert!(shows_in <= read::pending_sizes::SHOW_AFTER);

    // Draining ends that episode; one that has run for three seconds shows.
    instance.tracker.clear();
    instance
        .tracker
        .mark_started("/projects/file.txt", Duration::from_secs(3));
    let during = read::queries::get_dir_stats_on_volume(&test_volume_id(vid), "/projects")
        .expect("get_dir_stats")
        .expect("dir indexed");
    assert!(during.recursive_size_pending, "sustained pending work => flag true");

    // Draining clears the flag.
    instance.tracker.clear();
    let after = read::queries::get_dir_stats_on_volume(&test_volume_id(vid), "/projects")
        .expect("get_dir_stats")
        .expect("dir indexed");
    assert!(!after.recursive_size_pending, "after drain => flag false");
}
