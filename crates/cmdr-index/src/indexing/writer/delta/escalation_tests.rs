//! When a size delta is trusted, and when the walk recomputes from the children
//! instead: per field, with the stored row and the children deliberately telling
//! different stories, so the answer shows which of the two the walk used.

use super::*;
use crate::indexing::store::{DirStatsById, ROOT_ID};
use crate::indexing::writer::entry_fixtures::{dir_entry, file_entry};
use crate::indexing::writer::tests::setup_db;

/// (logical, physical, files, dirs), as deltas or as a row's four balances.
type Four = (i64, i64, i32, i32);

/// `ROOT` → `top`(10) → `sub`(11) + a 300-byte file. `top`'s stored balances are
/// `stored` (`None` leaves the row out), which never match those children.
fn top_holding(stored: Option<Four>) -> (rusqlite::Connection, tempfile::TempDir) {
    let (db_path, dir) = setup_db();
    let conn = IndexStore::open_write_connection(&db_path).unwrap();
    IndexStore::insert_entries_v2_batch(
        &conn,
        &[
            dir_entry(10, ROOT_ID, "top"),
            dir_entry(11, 10, "sub"),
            file_entry(12, 10, "file.bin", 300),
        ],
    )
    .unwrap();
    if let Some((logical, physical, files, dirs)) = stored {
        IndexStore::upsert_dir_stats_by_id(
            &conn,
            &[DirStatsById {
                entry_id: 10,
                recursive_logical_size: logical as u64,
                recursive_physical_size: physical as u64,
                recursive_file_count: files as u64,
                recursive_dir_count: dirs as u64,
                ..Default::default()
            }],
        )
        .unwrap();
    }
    (conn, dir)
}

fn top_after(conn: &rusqlite::Connection, (logical, physical, files, dirs): Four) -> Four {
    let repairs = DeferredRepairs::new();
    propagate_delta_by_id(conn, 10, logical, physical, files, dirs, &repairs);
    assert!(repairs.is_empty(), "nothing failed, so nothing is queued");
    let row = IndexStore::get_dir_stats_by_id(conn, 10).unwrap().expect("a row");
    (
        row.recursive_logical_size as i64,
        row.recursive_physical_size as i64,
        row.recursive_file_count as i32,
        row.recursive_dir_count as i32,
    )
}

/// What `top`'s children add up to.
const FROM_CHILDREN: Four = (300, 300, 1, 1);

/// One balance below zero is proof of drift on its own: the other three staying
/// positive says nothing about it.
#[test]
fn any_one_balance_below_zero_recomputes_the_folder() {
    for delta in [(-101, 0, 0, 0), (0, -101, 0, 0), (0, 0, -101, 0), (0, 0, 0, -101)] {
        let (conn, _dir) = top_holding(Some((100, 100, 100, 100)));
        assert_eq!(top_after(&conn, delta), FROM_CHILDREN, "delta {delta:?}");
    }
}

/// Landing on zero is an emptied folder, not drift. Recomputing it would cost a
/// `SUM` over the folder's children on every write anywhere below a folder with,
/// say, no subfolders, and warn about drift that isn't there.
#[test]
fn a_balance_that_lands_on_zero_is_trusted() {
    for delta in [(-100, 0, 0, 0), (0, -100, 0, 0), (0, 0, -100, 0), (0, 0, 0, -100)] {
        let (conn, _dir) = top_holding(Some((100, 100, 100, 100)));
        let expected = (100 + delta.0, 100 + delta.1, 100 + delta.2, 100 + delta.3);
        assert_eq!(top_after(&conn, delta), expected, "delta {delta:?}");
    }
}

/// A missing row can't be debited in any field: a row made up of the rest of the
/// delta would claim the folder holds only that.
#[test]
fn debiting_a_missing_row_recomputes_the_folder_whichever_field_shrinks() {
    for delta in [(-1, 5, 5, 5), (5, -1, 5, 5), (5, 5, -1, 5), (5, 5, 5, -1)] {
        let (conn, _dir) = top_holding(None);
        assert_eq!(top_after(&conn, delta), FROM_CHILDREN, "delta {delta:?}");
    }
}

/// A missing row that only gains is a folder nothing has counted yet, so it starts
/// from the delta, zero fields included.
#[test]
fn a_missing_row_that_only_gains_starts_from_the_delta() {
    for delta in [(0, 5, 5, 5), (5, 0, 5, 5), (5, 5, 0, 5), (5, 5, 5, 0)] {
        let (conn, _dir) = top_holding(None);
        assert_eq!(top_after(&conn, delta), delta, "delta {delta:?}");
    }
}
