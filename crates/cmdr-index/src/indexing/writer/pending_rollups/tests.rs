//! The roll-up queue on its own: coalescing, the yield's cost, and a chain that
//! can't be read. The writer-loop tests (transaction, re-queue, live changes in
//! between) are in `../aggregation/rollup_tests.rs`.

use cmdr_fs::testing::test_volume_id;

use super::*;
use crate::indexing::stress_test_helpers::check_db_consistency;
use crate::indexing::writer::entry_fixtures::{dir_entry, file_entry};
use crate::indexing::writer::tests::{settle_the_writer, setup_db};
use crate::indexing::writer::{AggSource, IndexWriter, WriteMessage};

fn rollups() -> PendingRollups {
    PendingRollups::new(&test_volume_id("test-volume"), Arc::new(RollupGauges::default()))
}

/// The whole point of the set: a burst of roots sharing one parent owes ONE
/// recompute, not one per root.
#[test]
fn a_burst_sharing_one_parent_queues_one_id() {
    let rollups = rollups();
    for _ in 0..10_000 {
        rollups.queue(42);
    }
    assert_eq!(rollups.owed_count(), 1, "one parent, one queued roll-up");
}

/// Distinct parents each keep their own entry: coalescing must never lose a
/// chain that nothing else is going to repair.
#[test]
fn distinct_parents_all_survive() {
    let rollups = rollups();
    for id in 1..=50 {
        rollups.queue(id);
    }
    assert_eq!(rollups.owed_count(), 50);
}

/// `ROOT` → `big`(10) → `width` mids, each with a sub holding one 1,000-byte file,
/// aggregated, then the mids, `big`, and the root drifted to zero bytes: every
/// one of them owes a recompute, and only a roll-up puts them back. Returns the
/// write connection (the writer is gone) and the mids.
fn drifted_tree(width: i64) -> (rusqlite::Connection, Vec<i64>, tempfile::TempDir) {
    let (db_path, dir) = setup_db();
    let writer = IndexWriter::spawn(&db_path, crate::NoopEventSink::shared()).unwrap();
    let mut entries = vec![dir_entry(10, ROOT_ID, "big")];
    let mids: Vec<i64> = (0..width).map(|index| 100 + index * 3).collect();
    for &mid in &mids {
        entries.push(dir_entry(mid, 10, &format!("mid-{mid}")));
        entries.push(dir_entry(mid + 1, mid, "sub"));
        entries.push(file_entry(mid + 2, mid + 1, "leaf", 1000));
    }
    writer.send(WriteMessage::InsertEntriesV2(entries)).unwrap();
    writer
        .send(WriteMessage::ComputeAllAggregates {
            source: AggSource::Maps,
        })
        .unwrap();
    settle_the_writer(&writer);
    writer.shutdown();

    let conn = IndexStore::open_write_connection(&db_path).unwrap();
    conn.execute(
        "UPDATE dir_stats SET recursive_logical_size = 0
         WHERE entry_id IN (SELECT id FROM entries WHERE parent_id = 10) OR entry_id IN (10, ?1)",
        [ROOT_ID],
    )
    .unwrap();
    (conn, mids, dir)
}

fn logical(conn: &rusqlite::Connection, id: i64) -> u64 {
    IndexStore::get_dir_stats_by_id(conn, id)
        .unwrap()
        .unwrap()
        .recursive_logical_size
}

/// **The yield must not re-read what it knew.** A message always waiting and a
/// slice too short for more than one recompute: the drain yields after every
/// folder. Throwing the chains away on each yield re-read one or two parents per
/// owed id per drain, `O(owed²)` reads (the PR #1485 review). The heap and the
/// depths survive the yield, so the reads stay linear in the folders owed, and
/// everything owed still settles, each folder once.
#[test]
fn a_drain_that_yields_every_folder_reads_each_parent_about_once() {
    const WIDTH: i64 = 200;
    let (conn, mids, _dir) = drifted_tree(WIDTH);
    let rollups = rollups();
    rollups.gauges.set_slice_for_test(Duration::from_nanos(1));
    for &mid in &mids {
        rollups.queue(mid);
    }
    let repairs = DeferredRepairs::new();

    let mut drains = 0;
    while !rollups.is_empty() {
        let drained = rollups.drain(&conn, &repairs, &|| true);
        drains += 1;
        assert!(drains <= WIDTH + 2, "every drain recomputes at least one folder");
        if !rollups.is_empty() {
            assert!(drained.owes_more, "a drain that left work owed says so");
        }
    }

    let owed = WIDTH as u64 + 2; // the mids, `big`, the root
    let gauges = &rollups.gauges;
    assert_eq!(gauges.recomputes.load(Ordering::Relaxed), owed, "each folder once");
    let reads = gauges.parent_reads.load(Ordering::Relaxed);
    assert!(
        reads <= 3 * owed,
        "{} for {}: a yield is re-reading chains it already read",
        pluralize(reads, "parent read"),
        pluralize(owed, "owed folder"),
    );
    assert!(
        gauges.yields.load(Ordering::Relaxed) >= WIDTH as u64,
        "it really did yield every time"
    );
    assert_eq!(gauges.owed.load(Ordering::Relaxed), 0);
    assert_eq!(logical(&conn, 10), WIDTH as u64 * 1000);
    assert_eq!(logical(&conn, ROOT_ID), WIDTH as u64 * 1000);
    check_db_consistency(&conn);
}

/// **A chain that can't be read never drops the queued folder.** Its ancestor's
/// parent read fails, so the depth is unknown: the folder is still owed, its
/// rewrite still owes its parent, and the ancestor whose parent read failed waits
/// for the next drain, which finishes the chain once the read works again.
#[test]
fn an_unreadable_chain_still_rolls_the_queued_folder_and_its_ancestors_up() {
    let (conn, mids, _dir) = drifted_tree(1);
    let mid = mids[0];
    let rollups = rollups();
    let repairs = DeferredRepairs::new();

    // `big`'s parent can't be read: `mid`'s depth walk breaks one level up.
    rollups.fail_parent_read_of.set(Some(10));
    rollups.queue(mid);
    rollups.drain(&conn, &repairs, &|| false);
    assert_eq!(logical(&conn, mid), 1000, "the queued folder rolled up anyway");
    assert_eq!(logical(&conn, 10), 1000, "and so did the parent its rewrite owed");
    assert_eq!(
        logical(&conn, ROOT_ID),
        0,
        "the root waits on the parent read that failed"
    );
    assert!(!rollups.is_empty(), "the failed read is still owed, never dropped");

    rollups.fail_parent_read_of.set(None);
    rollups.drain(&conn, &repairs, &|| false);
    assert!(rollups.is_empty());
    assert_eq!(logical(&conn, ROOT_ID), 1000, "the next drain finished the chain");
    check_db_consistency(&conn);
}

/// The queued folder's OWN parent read failing is the same story one level down.
#[test]
fn a_queued_folder_whose_parent_read_fails_waits_for_it() {
    let (conn, mids, _dir) = drifted_tree(1);
    let mid = mids[0];
    let rollups = rollups();
    let repairs = DeferredRepairs::new();

    rollups.fail_parent_read_of.set(Some(mid));
    rollups.queue(mid);
    rollups.drain(&conn, &repairs, &|| false);
    assert_eq!(logical(&conn, mid), 1000);
    assert_eq!(logical(&conn, 10), 0, "the parent is owed, not yet known");
    assert!(!rollups.is_empty());

    rollups.fail_parent_read_of.set(None);
    rollups.drain(&conn, &repairs, &|| false);
    assert!(rollups.is_empty());
    assert_eq!(logical(&conn, ROOT_ID), 1000);
    check_db_consistency(&conn);
}

/// A truncate takes the rows every owed id names, and the next rows reuse those ids,
/// so nothing of what was owed may outlive it: not a queued folder, a yielded drain's
/// leftovers, a sliced subtree, or a held backfill.
#[test]
fn a_truncate_leaves_nothing_owed() {
    let (conn, mids, _dir) = drifted_tree(3);
    let rollups = rollups();
    rollups.gauges.set_slice_for_test(Duration::from_nanos(1));
    for &mid in &mids {
        rollups.queue(mid);
    }
    let yielded = rollups.drain(&conn, &DeferredRepairs::new(), &|| true);
    assert!(yielded.owes_more, "precondition: the drain left folders in its heap");
    rollups.queue(mids[0]);
    rollups.queue_subtree(10);
    rollups.defer_backfill();

    rollups.clear();

    assert!(rollups.is_empty());
    assert!(!rollups.has_subtree_jobs());
    assert_eq!(
        rollups.gauges.owed.load(Ordering::Relaxed),
        0,
        "the heartbeat says so too"
    );
}

/// A whole volume's sliced aggregate ends at the root, which has no ancestor left to
/// roll up: the job's own writes are then the only news, and the panes must hear it.
#[test]
fn a_sliced_aggregate_of_the_whole_volume_says_sizes_moved() {
    let (conn, _mids, _dir) = drifted_tree(2);
    let signal = IndexFailureSignal::new(crate::NoopEventSink::shared());
    let rollups = rollups();
    let repairs = DeferredRepairs::new();
    let settle = || settle_the_ledger(&conn, &rollups, &repairs, &signal, &|| false);

    rollups.queue_subtree(ROOT_ID);
    assert!(settle().moved, "the drifted sizes were put right");
    assert!(rollups.is_empty());
    assert_eq!(logical(&conn, ROOT_ID), 2_000);

    rollups.queue_subtree(ROOT_ID);
    assert!(!settle().moved, "and a second pass over right sizes is no news");
}

/// A commit that fails puts back only the subtrees ITS settle aggregated. One an
/// earlier settle committed is done, and running it again would hold the writer for
/// nothing.
#[test]
fn a_failed_commit_brings_back_no_subtree_an_earlier_one_finished() {
    let (conn, mids, _dir) = drifted_tree(2);
    let signal = IndexFailureSignal::new(crate::NoopEventSink::shared());
    let rollups = rollups();
    let repairs = DeferredRepairs::new();
    let settle = || settle_the_ledger(&conn, &rollups, &repairs, &signal, &|| false);
    rollups.queue_subtree(mids[0]);
    settle();
    assert!(rollups.is_empty(), "precondition: the first subtree is done");

    rollups.queue(mids[1]);
    rollups.gauges.fail_commits.store(1, Ordering::Relaxed);
    assert!(settle().owes_more, "the roll-up is owed again");
    assert!(!rollups.has_subtree_jobs());
}

/// A folder and an ancestor of it, both owed: the deepest goes first, whichever was
/// queued with the higher id, so the ancestors they share are recomputed once. In any
/// other order the ancestor is right only after a second go, which on a wide folder
/// is what held the writer for an hour (#1480).
#[test]
fn an_ancestor_queued_beside_its_descendant_is_recomputed_once() {
    let (db_path, _dir) = setup_db();
    let conn = IndexStore::open_write_connection(&db_path).unwrap();
    // Ids falling with depth, so an order by id is the wrong one.
    IndexStore::insert_entries_v2_batch(
        &conn,
        &[
            dir_entry(50, ROOT_ID, "a"),
            dir_entry(40, 50, "b"),
            dir_entry(30, 40, "c"),
            dir_entry(20, 30, "d"),
            file_entry(60, 20, "leaf", 1000),
        ],
    )
    .unwrap();
    let rollups = rollups();
    // A full hour's slice: only a drain that ignores it stops early.
    rollups.gauges.set_slice_for_test(Duration::from_secs(3_600));
    rollups.queue(50);
    rollups.queue(20);

    let drained = rollups.drain(&conn, &DeferredRepairs::new(), &|| true);

    assert!(
        !drained.owes_more,
        "a waiting message doesn't cut a drain before its slice is up"
    );
    let recomputes = rollups.gauges.recomputes.load(Ordering::Relaxed);
    assert_eq!(recomputes, 5, "the four folders and the root, each once");
    check_db_consistency(&conn);
}

/// Settling roll-ups heals nothing by itself: an index whose ledger was never paid
/// stays unmarked, or its next launch would skip the rebuild that puts its sizes right.
#[test]
fn settling_an_unpaid_index_does_not_mark_it_healed() {
    let (conn, mids, _dir) = drifted_tree(1);
    let signal = IndexFailureSignal::new(crate::NoopEventSink::shared());
    let rollups = rollups();
    rollups.queue(mids[0]);

    settle_the_ledger(&conn, &rollups, &DeferredRepairs::new(), &signal, &|| false);

    assert!(rollups.is_empty(), "the roll-up settled");
    assert!(!IndexStore::ledger_heal_done(&conn).unwrap());
}

/// A deferred repair gets only so many tries, so it doesn't spend one on rows a
/// yielded drain is still about to change.
#[test]
fn deferred_repairs_wait_until_the_roll_ups_are_done() {
    let (conn, mids, _dir) = drifted_tree(3);
    let signal = IndexFailureSignal::new(crate::NoopEventSink::shared());
    let rollups = rollups();
    rollups.gauges.set_slice_for_test(Duration::from_nanos(1));
    for &mid in &mids {
        rollups.queue(mid);
    }
    let repairs = DeferredRepairs::new();
    repairs.queue(10, "test");

    assert!(settle_the_ledger(&conn, &rollups, &repairs, &signal, &|| true).owes_more);
    assert_eq!(repairs.pending_ids(), [10], "untouched while roll-ups are owed");

    settle_the_ledger(&conn, &rollups, &repairs, &signal, &|| false);
    assert!(repairs.is_empty() && rollups.is_empty());
}

/// A commit SQLite refuses leaves its transaction open. It has to be closed, or every
/// later write lands in a transaction nothing commits.
#[test]
fn a_refused_commit_leaves_no_transaction_open() {
    let (conn, _mids, _dir) = drifted_tree(1);
    // A foreign key checked only at the commit is the one way to have it refuse.
    conn.execute_batch(
        "PRAGMA foreign_keys = ON;
         CREATE TABLE owner (id INTEGER PRIMARY KEY);
         CREATE TABLE owned (owner_id INTEGER REFERENCES owner (id) DEFERRABLE INITIALLY DEFERRED);
         BEGIN IMMEDIATE;
         INSERT INTO owned VALUES (12345678);",
    )
    .unwrap();

    assert!(commit_the_drain(&conn, &RollupGauges::default()).is_err());

    assert!(conn.is_autocommit());
}

/// Its other half: a subtree aggregated in the settle whose commit failed never landed,
/// so it runs again, from its first folder.
#[test]
fn a_failed_commit_runs_the_subtree_it_finished_again() {
    let (conn, _mids, _dir) = drifted_tree(2);
    let signal = IndexFailureSignal::new(crate::NoopEventSink::shared());
    let rollups = rollups();
    let repairs = DeferredRepairs::new();
    let settle = || settle_the_ledger(&conn, &rollups, &repairs, &signal, &|| false);
    rollups.queue_subtree(10);

    rollups.gauges.fail_commits.store(1, Ordering::Relaxed);
    assert!(settle().owes_more);
    assert_eq!(logical(&conn, 10), 0, "precondition: nothing landed");
    settle();

    assert!(rollups.is_empty());
    check_db_consistency(&conn);
}
