//! Moving one row to a new parent or name in place, with its sizes, links, and coverage carried
//! over from the old ancestor chain to the new one.

use super::super::MutationTracker;
use super::super::delta::{propagate_delta_by_id, propagate_min_subtree_epoch, propagate_recursive_has_symlinks};
use super::super::repair::DeferredRepairs;
use super::{handle_delete_entry_by_id, handle_delete_subtree_by_id};
use crate::indexing::IndexFailureSignal;
use crate::indexing::store::{IndexStore, IndexStoreError};
use cmdr_fs::log_private::LogPrivate;

/// Move an existing entry to a new `(parent_id, name)`, preserving its
/// `entry_id` and (for directories) its `dir_stats`.
///
/// Used by the live event loop's rename pre-pass: when an `item_renamed`
/// event arrives whose new path has an inode that already exists in the DB
/// at a *different* `(parent_id, name)`, we rename the row in place rather
/// than going through delete+insert (which would lose `dir_stats`).
///
/// Cross-parent moves subtract the entry's contribution from the old
/// ancestor chain and add it to the new one. Same-parent renames don't
/// change ancestor totals so no propagation runs. The OR-aggregated
/// `recursive_has_symlinks` flag is recomputed both ways for cross-parent
/// moves: the old chain may need to clear it (if this was the last
/// symlink-bearing branch), the new chain may need to set it.
pub(in crate::indexing::writer) fn handle_move_entry_v2(
    conn: &rusqlite::Connection,
    entry_id: i64,
    new_parent_id: i64,
    new_name: String,
    mutation_tracker: &MutationTracker,
    repairs: &DeferredRepairs,
    signal: &IndexFailureSignal,
) {
    use crate::indexing::store::normalize_for_comparison;

    let old_entry = match IndexStore::get_entry_by_id(conn, entry_id) {
        Ok(Some(e)) => e,
        Ok(None) => {
            log::debug!(target: "indexing::writer", "MoveEntryV2: entry id={entry_id} no longer exists, skipping");
            return;
        }
        Err(e) => {
            signal.note(&e, &format!("MoveEntryV2 get_entry_by_id({entry_id})"));
            return;
        }
    };

    // Defensive no-op when the move would be a no-op anyway. Compares names
    // by their folded form so a rename that only changes case-folding
    // (e.g. NFD vs NFC on macOS) doesn't trigger spurious propagation.
    if old_entry.parent_id == new_parent_id
        && normalize_for_comparison(&old_entry.name) == normalize_for_comparison(&new_name)
    {
        log::debug!(
            target: "indexing::writer",
            "MoveEntryV2: id={entry_id} already at target (parent_id={new_parent_id}, new_name={new_name:?}), no-op",
            new_name = LogPrivate::name(&new_name),
        );
        return;
    }

    // ❌ Never put a directory under its own subtree: a recycled inode can match a stale ANCESTOR
    // row, and the cycle that move closes loops the delta walk below forever in the open batch,
    // wedging the writer. `DETAILS.md` § "Delta propagation and the search-generation coupling".
    match IndexStore::is_within_subtree(conn, entry_id, new_parent_id) {
        Ok(false) => {}
        Ok(true) => {
            log::warn!(
                target: "indexing::writer",
                "MoveEntryV2: refusing to move id={entry_id} under its own subtree (new parent id={new_parent_id}, name={new_name:?}); a recycled inode matched a stale row",
                new_name = LogPrivate::name(&new_name),
            );
            return;
        }
        Err(e) => {
            signal.note(&e, &format!("MoveEntryV2 cycle check for id={entry_id}"));
            return;
        }
    }

    // A different entry can already occupy the destination (parent_id, name_folded): the move
    // overwrote an existing file, or a concurrent upsert raced ahead of this message. On disk
    // the moved entry owns that name now, so delete the conflicting row first (subtree-aware,
    // with delta propagation); without this the UPDATE below fails the UNIQUE constraint and
    // the moved entry stays stuck at its old location until verification heals it.
    let new_name_folded = normalize_for_comparison(&new_name);
    match IndexStore::resolve_component(conn, new_parent_id, &new_name) {
        Ok(Some(conflicting_id)) if conflicting_id != entry_id => {
            log::debug!(
                target: "indexing::writer",
                "MoveEntryV2: id={conflicting_id} already at destination (parent_id={new_parent_id}, new_name={new_name:?}), replacing it with id={entry_id}",
                new_name = LogPrivate::name(&new_name),
            );
            let conflicting_is_dir = IndexStore::get_entry_by_id(conn, conflicting_id)
                .ok()
                .flatten()
                .map(|e| e.is_directory)
                .unwrap_or(false);
            // Move is a live-only message (never part of a bulk reconcile, which
            // emits only Upsert/Delete), so its internal deletes always propagate.
            if conflicting_is_dir {
                handle_delete_subtree_by_id(conn, conflicting_id, true, mutation_tracker, repairs, signal);
            } else {
                handle_delete_entry_by_id(conn, conflicting_id, true, mutation_tracker, repairs, signal);
            }
        }
        Ok(_) => {}
        Err(e) => {
            signal.note(&e, &format!("MoveEntryV2 destination lookup for id={entry_id}"));
            return;
        }
    }
    if let Err(e) = conn.execute(
        "UPDATE entries SET parent_id = ?1, name = ?2, name_folded = ?3 WHERE id = ?4",
        rusqlite::params![new_parent_id, new_name, new_name_folded, entry_id],
    ) {
        signal.note(
            &IndexStoreError::from(e),
            &format!("MoveEntryV2 update for id={entry_id}"),
        );
        return;
    }

    log::debug!(
        target: "indexing::writer",
        "MoveEntryV2: id={entry_id} from={:?} to={:?} (parent_id {} → {})",
        LogPrivate::name(&old_entry.name),
        LogPrivate::name(&new_name),
        old_entry.parent_id,
        new_parent_id,
    );

    // Same-parent rename: ancestor totals unchanged, just the row's name moved.
    if old_entry.parent_id == new_parent_id {
        mutation_tracker.bump();
        return;
    }

    // Cross-parent move: subtract from the old chain, add to the new chain.
    let (logical_delta, physical_delta, file_delta, dir_delta) = if old_entry.is_directory {
        let totals = IndexStore::get_dir_stats_by_id(conn, entry_id).ok().flatten();
        let (logical, physical, files, dirs) = match totals {
            Some(s) => (
                s.recursive_logical_size as i64,
                s.recursive_physical_size as i64,
                s.recursive_file_count as i64,
                s.recursive_dir_count as i64,
            ),
            None => (0, 0, 0, 0),
        };
        // The directory itself contributes one to the dir count of every ancestor.
        (logical, physical, files as i32, (dirs + 1) as i32)
    } else {
        (
            old_entry.logical_size.unwrap_or(0) as i64,
            old_entry.physical_size.unwrap_or(0) as i64,
            1,
            0,
        )
    };

    propagate_delta_by_id(
        conn,
        old_entry.parent_id,
        -logical_delta,
        -physical_delta,
        -file_delta,
        -dir_delta,
        repairs,
    );
    propagate_delta_by_id(
        conn,
        new_parent_id,
        logical_delta,
        physical_delta,
        file_delta,
        dir_delta,
        repairs,
    );

    // The `recursive_has_symlinks` flag may flip on either chain. The old
    // chain might lose its only symlink-bearing descendant; the new chain
    // might gain one. `propagate_recursive_has_symlinks` is monotonic on
    // additions and recomputes correctly on removals, so calling it on both
    // is safe and stops walking as soon as a value stabilizes.
    if old_entry.is_symlink {
        propagate_recursive_has_symlinks(conn, old_entry.parent_id, repairs);
        propagate_recursive_has_symlinks(conn, new_parent_id, repairs);
    } else if old_entry.is_directory {
        let had_symlinks = IndexStore::get_dir_stats_by_id(conn, entry_id)
            .ok()
            .flatten()
            .map(|s| s.recursive_has_symlinks)
            .unwrap_or(false);
        if had_symlinks {
            propagate_recursive_has_symlinks(conn, old_entry.parent_id, repairs);
            propagate_recursive_has_symlinks(conn, new_parent_id, repairs);
        }
    }

    // Coverage changes on BOTH ancestor chains when a (possibly incomplete)
    // subtree moves: the old chain may RISE (the incomplete child left), the new
    // chain may DROP (it arrived). The moved subtree's own `min_subtree_epoch` is
    // unchanged (it moved intact), so recompute only the two ancestor chains —
    // mirroring the dual-chain `recursive_has_symlinks` recompute above.
    if old_entry.is_directory {
        propagate_min_subtree_epoch(conn, old_entry.parent_id, repairs);
        propagate_min_subtree_epoch(conn, new_parent_id, repairs);
    }

    mutation_tracker.bump();
}
