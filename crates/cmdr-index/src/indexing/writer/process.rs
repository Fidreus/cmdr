//! What each [`WriteMessage`] does once the writer thread takes it: one arm per message, handed
//! to the file that owns the work. The loop around it is in `mod.rs`.

use super::aggregation::{
    handle_backfill_missing_dir_stats, handle_compute_all_aggregates, handle_compute_partial_aggregates,
    handle_compute_subtree_aggregates,
};
use super::batch::{BatchRole, ImplicitBatch};
use super::delta::{propagate_delta_by_id, propagate_min_subtree_epoch};
use super::entries::{
    handle_delete_entry_by_id, handle_delete_subtree_by_id, handle_insert_entries_v2, handle_move_entry_v2,
    handle_truncate_data, handle_upsert_entry_v2,
};
use super::maintenance::{request_wal_checkpoint, run_deferred_wal_checkpoint};
use super::pending_rollups::PendingRollups;
use super::probe_stats::ProbeStats;
use super::repair::DeferredRepairs;
use super::tag_ledger::TagLedger;
use super::vacuum::VacuumWork;
use super::{AccumulatorMaps, AggSource, MutationTracker, WriteMessage, abandoned_retry, batch};
use crate::indexing::events::{EventSink, emit_dir_updated};
use crate::indexing::store::{IndexStore, UnreadableCause};
use crate::indexing::{IndexFailureSignal, store};
use cmdr_fs::pluralize::pluralize;
use cmdr_fs::volume::VolumeId;
use std::sync::atomic::{AtomicI64, AtomicU64};
use std::time::Instant;

/// Whether a sender's explicit transaction is open on the connection: a
/// transaction is open, and it isn't the loop's own implicit batch.
pub(super) fn explicit_transaction_open(conn: &rusqlite::Connection, batch: &ImplicitBatch) -> bool {
    !conn.is_autocommit() && !batch.is_open(conn)
}

/// Process a single message. Returns `true` if the thread should exit.
#[allow(clippy::too_many_arguments, reason = "writer-loop ambient state")]
pub(super) fn process_message(
    conn: &rusqlite::Connection,
    msg: WriteMessage,
    accumulator: &mut AccumulatorMaps,
    events: &dyn EventSink,
    volume_id: &VolumeId,
    expected_total_entries: &AtomicU64,
    last_full_aggregate_ms: &AtomicU64,
    next_id: &AtomicI64,
    mutation_tracker: &MutationTracker,
    probe: &mut ProbeStats,
    propagate_deltas: &mut bool,
    heal_latch: &mut bool,
    deferred_checkpoint: &mut bool,
    vacuum: &mut VacuumWork,
    repairs: &DeferredRepairs,
    rollups: &PendingRollups,
    tag_ledger: &TagLedger,
    signal: &IndexFailureSignal,
) -> bool {
    match msg {
        // ── Integer-keyed variants ───────────────────────────────────
        WriteMessage::InsertEntriesV2(entries) => {
            handle_insert_entries_v2(
                conn,
                entries,
                Some(accumulator),
                events,
                volume_id,
                expected_total_entries,
                mutation_tracker,
                tag_ledger,
                signal,
            );
        }
        WriteMessage::InsertSubtreeEntries(entries) => {
            handle_insert_entries_v2(
                conn,
                entries,
                None,
                events,
                volume_id,
                expected_total_entries,
                mutation_tracker,
                tag_ledger,
                signal,
            );
        }
        WriteMessage::UpsertEntryV2 {
            parent_id,
            name,
            is_directory,
            is_symlink,
            logical_size,
            physical_size,
            modified_at,
            inode,
            nlink,
            tags,
        } => {
            handle_upsert_entry_v2(
                conn,
                parent_id,
                name,
                is_directory,
                is_symlink,
                logical_size,
                physical_size,
                modified_at,
                inode,
                nlink,
                tags,
                next_id,
                mutation_tracker,
                *propagate_deltas,
                repairs,
                tag_ledger,
                signal,
            );
        }
        WriteMessage::SetEntryTags { entry_id, tags } => {
            // No MutationTracker::bump() for tags: search reads them from the table, never from
            // the rows it holds in memory.
            if let Err(e) = IndexStore::set_entry_tags(conn, entry_id, &tags) {
                signal.note(&e, &format!("set_entry_tags id={entry_id}"));
            }
        }
        WriteMessage::StoreTagBatch(tag_batch) => tag_ledger.take_batch(conn, &tag_batch, signal),
        WriteMessage::ReadAllTagsAgain => tag_ledger.start_over(conn, signal),
        WriteMessage::MoveEntryV2 {
            entry_id,
            new_parent_id,
            new_name,
        } => {
            handle_move_entry_v2(
                conn,
                entry_id,
                new_parent_id,
                new_name,
                mutation_tracker,
                repairs,
                signal,
            );
        }
        WriteMessage::ResolveThenWrite(resolve) => {
            for write in resolve(conn) {
                debug_assert!(
                    matches!(batch::role(&write), BatchRole::Mutation),
                    "a resolver returned a {}, which can't join the open batch",
                    write.kind()
                );
                if process_message(
                    conn,
                    write,
                    accumulator,
                    events,
                    volume_id,
                    expected_total_entries,
                    last_full_aggregate_ms,
                    next_id,
                    mutation_tracker,
                    probe,
                    propagate_deltas,
                    heal_latch,
                    deferred_checkpoint,
                    vacuum,
                    repairs,
                    rollups,
                    tag_ledger,
                    signal,
                ) {
                    return true;
                }
            }
        }
        WriteMessage::DeleteEntryById(entry_id) => {
            mutation_tracker.record_delete_entry();
            handle_delete_entry_by_id(conn, entry_id, *propagate_deltas, mutation_tracker, repairs, signal);
        }
        WriteMessage::DeleteSubtreeById(root_id) => {
            mutation_tracker.record_delete_subtree();
            handle_delete_subtree_by_id(conn, root_id, *propagate_deltas, mutation_tracker, repairs, signal);
        }
        WriteMessage::DeleteDescendantsById(root_id) => {
            // No delta propagation: the subtree will be immediately re-scanned and
            // ComputeSubtreeAggregates will recompute stats for the subtree root.
            if let Err(e) = IndexStore::delete_descendants_by_id(conn, root_id) {
                signal.note(&e, &format!("delete_descendants_by_id id={root_id}"));
            }
        }
        WriteMessage::PropagateDeltaById {
            entry_id,
            logical_size_delta,
            physical_size_delta,
            file_count_delta,
            dir_count_delta,
        } => {
            propagate_delta_by_id(
                conn,
                entry_id,
                logical_size_delta,
                physical_size_delta,
                file_count_delta,
                dir_count_delta,
                repairs,
            );
        }
        WriteMessage::PropagateMinSubtreeEpoch(start_id) => {
            propagate_min_subtree_epoch(conn, start_id, repairs);
        }
        WriteMessage::TruncateData => {
            handle_truncate_data(
                conn,
                accumulator,
                expected_total_entries,
                next_id,
                mutation_tracker,
                tag_ledger,
                signal,
            );
            // The tables are gone, so both queues name rows that no longer exist. Why a
            // drain afterwards is worse than a no-op: `pending_rollups.rs`.
            repairs.clear();
            rollups.clear();
            vacuum.pause_for_rebuild();
        }
        WriteMessage::ComputeAllAggregates { source } => {
            vacuum.rebuild_settled();
            handle_compute_all_aggregates(
                conn,
                accumulator,
                events,
                volume_id,
                expected_total_entries,
                last_full_aggregate_ms,
                source,
                heal_latch,
                signal,
            );
        }
        WriteMessage::ComputePartialAggregates { hot_paths, source } => {
            handle_compute_partial_aggregates(conn, accumulator, events, hot_paths, source, signal);
        }
        WriteMessage::ComputeSubtreeAggregates { root_id } => {
            handle_compute_subtree_aggregates(conn, root_id, rollups, signal);
        }
        WriteMessage::UpdateLastEventId(id) => {
            if let Err(e) = IndexStore::update_meta(conn, "last_event_id", &id.to_string()) {
                signal.note(&e, "update last_event_id");
            }
        }
        WriteMessage::UpdateMeta { key, value } => {
            if let Err(e) = IndexStore::update_meta(conn, &key, &value) {
                signal.note(&e, &format!("update_meta({key})"));
            }
        }
        WriteMessage::DeleteMeta(key) => {
            if let Err(e) = IndexStore::delete_meta(conn, &key) {
                signal.note(&e, &format!("delete_meta({key})"));
            }
        }
        WriteMessage::MarkDirsListed { ids, epoch } => {
            // No MutationTracker::bump(): stamping coverage changes nothing
            // search indexes, so it must not trigger a root-search reload.
            if let Err(e) = IndexStore::mark_dirs_listed(conn, &ids, epoch) {
                signal.note(&e, &format!("mark_dirs_listed (count={}, epoch={epoch})", ids.len()));
            }
        }
        WriteMessage::MarkDirsUnreadable { ids, cause } => {
            // No MutationTracker::bump(), same reasoning as MarkDirsListed.
            if let Err(e) = IndexStore::mark_dirs_unreadable(conn, &ids, Some(cause)) {
                signal.note(&e, &format!("mark_dirs_unreadable (count={})", ids.len()));
            }
            // Abandoned ground is the only kind Cmdr retries, so it's the only kind
            // that opens a retry window. Armed HERE rather than by the walk, so the
            // window and the rows it speaks for commit through one connection in one
            // order.
            if cause == UnreadableCause::Abandoned
                && let Err(e) = abandoned_retry::arm(conn, store::now_unix())
            {
                signal.note(&e, "arm the abandoned-ground retry");
            }
        }
        WriteMessage::ClearAbandonedIfArmed => {
            // No MutationTracker::bump(), same reasoning as MarkDirsListed.
            match abandoned_retry::clear_if_armed(conn) {
                Ok(Some(cleared)) if cleared > 0 => log::info!(
                    target: "cmdr_index::indexing::writer",
                    "Index writer: a fresh start reopened {} an earlier session gave up on, so this walk tries them again",
                    pluralize(cleared as u64, "dir")
                ),
                Ok(_) => {}
                Err(e) => {
                    signal.note(&e, "reopen abandoned ground for a fresh start");
                }
            }
        }
        WriteMessage::ClearAbandonedIfDue => {
            // No MutationTracker::bump(), same reasoning as MarkDirsListed.
            match abandoned_retry::clear_if_due(conn, store::now_unix()) {
                Ok(Some(cleared)) if cleared > 0 => log::info!(
                    target: "cmdr_index::indexing::writer",
                    "Index writer: reopening {} given up on, so the next walk over them tries again",
                    pluralize(cleared as u64, "dir")
                ),
                Ok(_) => {}
                Err(e) => {
                    signal.note(&e, "clear abandoned ground");
                }
            }
        }
        WriteMessage::BumpCurrentEpoch => {
            // No MutationTracker::bump(): a meta-only write, nothing search cares
            // about (same policy as MarkDirsListed/UpdateMeta).
            match IndexStore::bump_current_epoch(conn) {
                Ok(epoch) => {
                    log::debug!(target: "cmdr_index::indexing::writer", "Index writer: bumped current_epoch to {epoch}")
                }
                Err(e) => {
                    signal.note(&e, "bump_current_epoch");
                }
            }
        }
        #[cfg(test)]
        WriteMessage::GetEntryCount(reply) => {
            let result = IndexStore::get_entry_count(conn);
            // If the receiver dropped, that's fine; ignore the send error
            let _ = reply.send(result);
        }
        WriteMessage::Flush(reply) => {
            // No line here. Flushes are frequent (~2,600 an hour on an ordinary
            // build machine, the second-biggest source in the whole log) and both
            // things this used to say already ride the 5 s summary above, which
            // counts flushes in its breakdown and carries the running total.
            // All prior messages have been processed; signal the caller.
            reply.send();
        }
        WriteMessage::SetDeltaPropagation(enabled) => {
            // A control message, not a mutation: it only flips ambient writer
            // state, so no `MutationTracker::bump()` and nothing search cares about.
            log::debug!(target: "cmdr_index::indexing::writer", "Writer: SetDeltaPropagation({enabled})");
            *propagate_deltas = enabled;
        }
        WriteMessage::BeginTransaction(_) => {
            log::debug!(target: "cmdr_index::indexing::writer", "Writer: BEGIN IMMEDIATE transaction");
            if let Err(e) = conn.execute_batch("BEGIN IMMEDIATE") {
                log::warn!(target: "cmdr_index::indexing::writer", "Index writer: BEGIN TRANSACTION failed: {e}");
            }
        }
        WriteMessage::CommitTransaction(_) => {
            let t = Instant::now();
            if let Err(e) = conn.execute_batch("COMMIT") {
                log::warn!(target: "cmdr_index::indexing::writer", "Index writer: COMMIT failed: {e}");
            }
            let elapsed = t.elapsed();
            probe.time_in_commit += elapsed;
            probe.transaction_commits += 1;
            let elapsed_ms = elapsed.as_millis();
            log::debug!(target: "cmdr_index::indexing::writer", "Writer: COMMIT transaction ({elapsed_ms}ms)");
            if elapsed_ms > 50 {
                log::info!(
                   target: "stall_probe::writer",
                    "commit_slow ms={elapsed_ms}",
                );
            }
            // The batch is closed, so a maintenance tick parked during it can run
            // now. A long batch (a journal replay) is exactly when the WAL grew
            // most, so this is the truncate that matters.
            run_deferred_wal_checkpoint(conn, signal, deferred_checkpoint);
        }
        WriteMessage::BackfillMissingDirStats => {
            handle_backfill_missing_dir_stats(conn, repairs, rollups, signal);
        }
        WriteMessage::ArmLedgerHealLatch { empty_index } => {
            // A control message, not a mutation (no `MutationTracker::bump()`):
            // it only arms ambient writer state. The next successful full
            // aggregate consumes it. Idempotent — re-arming an already-armed
            // latch is a no-op.
            log::debug!(target: "cmdr_index::indexing::writer", "Writer: ArmLedgerHealLatch (empty index: {empty_index})");
            *heal_latch = true;
            rollups.set_latch_for_empty_index(empty_index);
        }
        WriteMessage::MarkLedgerUnpaid => {
            // Durable first, latch second: if the process dies between them the
            // DB still says "unpaid" and the next launch heals. The reverse order
            // could lose the debt entirely.
            if let Err(e) = IndexStore::clear_ledger_heal_done(conn) {
                signal.note(&e, "clear_ledger_heal_done");
            }
            *heal_latch = true;
            rollups.set_latch_for_empty_index(false);
        }
        WriteMessage::PayLedgerIfUnpaid => {
            // The bulk walk ended, finished or not; its own aggregate (or this one)
            // closes any rebuild the vacuum was waiting on.
            vacuum.rebuild_settled();
            if *heal_latch && rollups.latch_is_for_empty_index() {
                // Nothing predates this session's own exact work, so the rows are
                // right once the roll-ups (and any sliced aggregate) settle: no
                // full rebuild. The key lands then, so a crash before it leaves the
                // next launch a full heal.
                log::debug!(target: "cmdr_index::indexing::writer", "Writer: the index started empty, so it's paid once the roll-ups settle");
                *heal_latch = false;
                rollups.mark_paid_when_settled(conn, signal);
            } else if *heal_latch {
                log::debug!(target: "cmdr_index::indexing::writer", "Writer: bulk window closed unpaid, rebuilding aggregates");
                handle_compute_all_aggregates(
                    conn,
                    accumulator,
                    events,
                    volume_id,
                    expected_total_entries,
                    last_full_aggregate_ms,
                    AggSource::Sql,
                    heal_latch,
                    signal,
                );
            }
        }
        WriteMessage::IncrementalVacuum => {
            vacuum.on_tick(conn, signal);
        }
        WriteMessage::WalCheckpoint => {
            request_wal_checkpoint(conn, signal, deferred_checkpoint);
        }
        WriteMessage::EmitDirUpdated(paths) => {
            #[cfg(test)]
            mutation_tracker.record_emit(&paths);
            emit_dir_updated(events, paths);
        }
        WriteMessage::Shutdown => return true,
    }
    false
}
