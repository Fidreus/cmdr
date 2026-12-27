//! What can be asked of the writer thread: every [`WriteMessage`], plus what some of them carry (the
//! source an aggregate computes from, where a flush's reply goes, and the token a transaction needs).
//! What each one does is `process_message` in `process.rs`.

use super::tag_ledger::TagBatch;
#[cfg(test)]
use crate::indexing::store::IndexStoreError;
use crate::indexing::store::{EntryRow, UnreadableCause};
use cmdr_fs::entry::TagRef;
use std::sync::mpsc;
use tokio::sync::oneshot;

/// Capacity of the bounded writer channel. When full, senders block,
/// providing natural backpressure instead of unbounded memory growth.
pub(super) const WRITER_CHANNEL_CAPACITY: usize = 20_000;

/// Which source a `Compute*Aggregates` pass computes its sizes from.
///
/// Carried on both `ComputeAllAggregates` and `ComputePartialAggregates` (NOT
/// sniffed from `propagate_deltas` or map emptiness) so the handler routes
/// deterministically — the key defense against Leak D, where a verification
/// subtree scan's `InsertEntriesV2` leaves the accumulator maps holding
/// subtree-only data and a `Maps`-sniffing full aggregate would then roll every
/// out-of-subtree dir up from zero.
///
/// - `Maps`: the writer's in-memory accumulator maps, populated only by
///   `InsertEntriesV2`. Correct for fresh guarded-walker scans (the full scan's
///   completion). On `ComputeAllAggregates`, empty maps fall back to the SQL path
///   (an explicitly-`Maps` sender whose maps got consumed must not treat "empty"
///   as "everything is zero"); on `ComputePartialAggregates`, empty maps are a
///   deliberate no-op (see that handler).
/// - `Sql`: the committed `entries` / `dir_stats` rows. Ignores the accumulator
///   entirely, so it works for ALL write paths (the guarded walker, `UpsertEntryV2`
///   reconcile, network) AND stays correct even when the maps are polluted by an
///   interleaving subtree scan. The reconcile finish and the one-shot heal send this.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AggSource {
    Maps,
    Sql,
}

/// What [`WriteMessage::ResolveThenWrite`] runs on the writer's connection: the
/// writes a change maps to, given everything committed or batched before it.
pub type Resolver = Box<dyn FnOnce(&rusqlite::Connection) -> Vec<WriteMessage> + Send>;

/// Messages sent to the writer thread via a bounded mpsc channel.
pub enum WriteMessage {
    /// A fresh FULL scan's batch of entries with pre-assigned integer IDs. Also
    /// feeds the accumulator maps that scan's `ComputeAllAggregates { source: Maps }`
    /// reads. ❌ Only a whole-volume walk sends it; every other walk sends
    /// [`WriteMessage::InsertSubtreeEntries`].
    InsertEntriesV2(Vec<EntryRow>),
    /// A subtree or cover walk's batch: the same insert as `InsertEntriesV2`, minus
    /// the accumulator maps. Those walks end in `ComputeSubtreeAggregates`, which
    /// never reads the maps, so feeding them only held memory nothing used until
    /// the next full aggregate (81 MB after a phased first index of a 7.2M-entry
    /// boot volume, #1296).
    InsertSubtreeEntries(Vec<EntryRow>),
    /// Watcher/reconciler: upsert a single entry by parent_id + name.
    /// The writer resolves or inserts using integer keys.
    UpsertEntryV2 {
        parent_id: i64,
        name: String,
        is_directory: bool,
        is_symlink: bool,
        logical_size: Option<u64>,
        physical_size: Option<u64>,
        modified_at: Option<u64>,
        inode: Option<u64>,
        nlink: Option<u64>,
        /// Its Finder tags now, where an empty list clears what the row held. `None` when the
        /// sender didn't read them: a row already there keeps its own, and a new one waits for
        /// the tag pass.
        tags: Option<Vec<TagRef>>,
    },
    /// The rename pre-pass read a moved entry's tags along with its new place. Follows its
    /// `MoveEntryV2`: the event that carried the rename can carry a tag change too.
    SetEntryTags { entry_id: i64, tags: Vec<TagRef> },
    /// One stretch of the tag pass (`lifecycle/tag_pass.rs`).
    StoreTagBatch(TagBatch),
    /// A full rescan ended, and tags may have changed while nothing watched: read them all again.
    ReadAllTagsAgain,
    /// Live event loop's rename pre-pass: move an existing entry to a new
    /// `(parent_id, name)`, preserving its `entry_id` (and therefore any
    /// `dir_stats` for directories). Detected by inode match against the
    /// post-rename path. Cross-parent moves propagate the entry's contribution
    /// down the old ancestor chain and up the new one. Same-parent renames
    /// don't change ancestor totals so no propagation is needed.
    MoveEntryV2 {
        entry_id: i64,
        new_parent_id: i64,
        new_name: String,
    },
    /// A live change whose ids are looked up on the WRITER's connection, at its
    /// turn in the queue, and whose writes then run in place.
    ///
    /// For a change that names rows by path (a listing patch's `Renamed` or
    /// `Removed`). Looked up on a read connection when it's queued, it misses
    /// every row an earlier message still holds uncommitted in the batch, so a
    /// rename right behind its create upserted the new name and left the old row
    /// for good. Here it sees exactly what every message before it wrote. The
    /// resolver may return mutations only (`BatchRole::Mutation`): they join the
    /// batch this message opened.
    ResolveThenWrite(Resolver),
    /// Watcher: delete a single entry and its dir_stats by entry ID.
    DeleteEntryById(i64),
    /// Watcher: delete a subtree (directory removed with all children) by entry ID.
    DeleteSubtreeById(i64),
    /// Scanner: delete all descendants of an entry before a subtree rescan.
    /// Prevents orphaned entries when re-scanning an already-indexed subtree.
    DeleteDescendantsById(i64),
    /// Watcher: incremental delta propagation walking the parent_id chain.
    ///
    /// Nothing in production sends this today: the scoped-recompute path repairs
    /// the ancestor chain in the same message instead, which is race-free by
    /// construction (`aggregation.rs`). The writer still HANDLES it, and the
    /// repair and delta tests send it to pin what it does with a negative delta
    /// against a missing `dir_stats` row. Keep it until that capability is
    /// deliberately retired, not as a side effect of a visibility change.
    #[allow(
        dead_code,
        reason = "a supported writer message; only tests send it today, see above"
    )]
    PropagateDeltaById {
        entry_id: i64,
        logical_size_delta: i64,
        physical_size_delta: i64,
        file_count_delta: i32,
        dir_count_delta: i32,
    },
    /// Recompute `min_subtree_epoch` up the parent chain starting at `start_id`.
    /// Fired by the off-writer-thread fill paths (`reconcile_subtree`, the
    /// verifier's `scan_subtree`) AFTER they have marked the dirs they listed,
    /// so ancestors lift their coverage. The in-writer shape-change handlers
    /// (`UpsertEntryV2`/delete/move) call `propagate_min_subtree_epoch` directly
    /// and don't need this message. Coverage-only, so no generation bump.
    PropagateMinSubtreeEpoch(i64),
    /// Full scan / reconcile complete: trigger bottom-up aggregation for all
    /// directories.
    ///
    /// `source` selects where the sizes come from (see [`AggSource`]). `Maps`
    /// (fresh full-scan completions) uses the in-memory accumulator, falling back
    /// to SQL when the maps are empty; `Sql` (the reconcile finish, the one-shot
    /// heal) recomputes from committed rows and ignores the accumulator — the
    /// Leak-D defense, since a verification subtree scan can leave the maps holding
    /// subtree-only data. The subtree handler deliberately does NOT clear the
    /// accumulator, so declaring the source is what keeps a polluted map from
    /// poisoning this aggregate.
    ComputeAllAggregates { source: AggSource },
    /// Mid-scan: compute partial recursive sizes and write a bounded subset of
    /// dir_stats rows so visible listings can show growing sizes during the scan.
    ///
    /// `source` selects where the sizes come from (see [`AggSource`]):
    /// `Maps` borrows the in-memory accumulator maps read-only (MUST NOT clear or
    /// mutate them — the final ComputeAllAggregates depends on them; no SQL
    /// fallback on empty maps), `Sql` recomputes from committed rows scoped to the
    /// hot dirs (works on reconcile/network where the maps are empty).
    ComputePartialAggregates {
        /// Directories whose `dir_stats` should be written, because a pane is
        /// currently showing them ("hot" paths). Already firmlink-normalized by
        /// the sender; for the `Sql` source they're index-relative
        /// (volume-root-stripped).
        hot_paths: Vec<String>,
        /// Which source to compute from. `Maps` preserves today's behavior
        /// byte-for-byte; `Sql` is the unified path.
        source: AggSource,
    },
    /// Subtree scan complete: trigger aggregation for a subtree only, keyed by
    /// the subtree root's entry id. The id (not a path) is carried so a rename or
    /// delete landing between send and process can't make the aggregate — and the
    /// ancestor repair that follows it — silently no-op after the destructive
    /// `DeleteDescendantsById` already ran.
    ComputeSubtreeAggregates { root_id: i64 },
    /// Store the last processed FSEvents event ID.
    UpdateLastEventId(u64),
    /// Update a meta key.
    UpdateMeta { key: String, value: String },
    /// Delete a meta key (no-op if absent). Used at scan start to clear the
    /// previous `scan_completed_at` so a killed rescan heals to a fresh scan
    /// instead of replaying on top of a gutted index. Not search-relevant, so
    /// (like `UpdateMeta`) it does NOT bump the writer generation.
    DeleteMeta(String),
    /// Stamp the given directories' `listed_epoch` (their direct contents were
    /// successfully listed at `epoch`). The scanner ACCUMULATES the ids of every
    /// successfully-listed dir and sends this ONCE after the final
    /// `flush_batch` and BEFORE `ComputeAllAggregates`, so every entry row is
    /// already committed-in-order when the PK-keyed `UPDATE` runs (a per-dir
    /// emit could update a row still pending in an unflushed batch, leaving it
    /// `listed_epoch=0` forever). Like `UpdateMeta`/`DeleteMeta`, it does NOT
    /// bump the writer generation: it changes nothing search cares about, so it
    /// must not thrash a root-search reload each scan. See the "Honest sizes"
    /// model in `indexing/DETAILS.md`.
    MarkDirsListed { ids: Vec<i64>, epoch: u64 },
    /// Stamp the given directories as ones nothing is going to read into, so the
    /// coverage frontier stops handing them to every later search — and say WHY,
    /// because the two causes reach the user as different sentences.
    ///
    /// Sent by the walk that met the refusal, after its marks. It does NOT touch
    /// `listed_epoch`, so the directory stays honestly unlisted and its ancestors'
    /// sizes stay a lower bound; all it buys is that the frontier can report it
    /// instead of re-offering it forever. `MarkDirsListed` clears the cause, so a
    /// later successful listing (Full Disk Access granted) heals it with no
    /// rebuild. Like `MarkDirsListed`, no generation bump.
    MarkDirsUnreadable { ids: Vec<i64>, cause: UnreadableCause },
    /// The maintenance timer's periodic nudge to reopen ground a walk gave up on.
    ///
    /// Clears every [`UnreadableCause::Abandoned`] cause IF this volume's retry
    /// window has elapsed, and no-ops otherwise. The whole decision runs on the
    /// writer thread because every input to it lives in this database
    /// (`abandoned_retry.rs`): the window's own state, and whether there is
    /// anything left to clear at all. A caller deciding on a read connection would
    /// race the writes that move the window, and it would have to pay a full
    /// `entries` scan just to ask. ❌ Never send a plain "clear it" instead — a
    /// cleared cause reopens the frontier, so an ungated retry re-pays a wedged
    /// mount's stall timeouts on every cycle. Like `MarkDirsListed`, no generation
    /// bump.
    ClearAbandonedIfDue,
    /// Reopen every [`UnreadableCause::Abandoned`] directory on this volume if any
    /// are waiting, whatever the retry backoff says.
    ///
    /// Sent by a `LocalExternal` start before its first walk. Last session's marks
    /// include every read that failed because the drive was on its way out, and the
    /// walk about to run is the cheapest retry of that ground there is; a drive that
    /// just came back should not wait out a backoff earned by a drive that was
    /// wedged. Gated on the window EXISTING (a `meta` read), ❌ never an
    /// unconditional clear: `unreadable_cause` carries no index, so a speculative
    /// one is a full scan of every row on the volume. Like `MarkDirsListed`, no
    /// generation bump.
    ClearAbandonedIfArmed,
    /// Bump the volume's `current_epoch` by one and persist it (a continuity
    /// break: reconnect/rescan, watcher death, overflow, disconnect, or a
    /// launch-loading-Stale). A scan/reconcile only STAMPS `listed_epoch` with
    /// the value, never bumps. Routed through the writer to honor the
    /// single-writer-per-DB invariant. Like `UpdateMeta`/`MarkDirsListed`, it
    /// does NOT bump the writer generation: it touches only `meta`, nothing
    /// search indexes. At a scan-start funnel, the caller `flush`es after this so
    /// the bump is committed BEFORE the scan thread reads `current_epoch` on its
    /// own connection. See the "Honest sizes" epoch model in `indexing/DETAILS.md`.
    BumpCurrentEpoch,
    /// Request current entry count (for progress reporting).
    #[cfg(test)]
    GetEntryCount(oneshot::Sender<Result<u64, IndexStoreError>>),
    /// Flush: confirms all prior messages have been committed.
    /// The writer responds through the channel after processing this message.
    Flush(FlushReply),
    /// Truncate `entries` and `dir_stats` tables and drop `meta.last_event_id` (the
    /// position those rows were current to), keeping the rest of `meta`.
    /// Used before a full rescan so the scan starts from a clean slate.
    TruncateData,
    /// Toggle per-entry ancestor `dir_stats` propagation on the writer thread.
    ///
    /// The FULL reconcile (local `run_local_reconcile` + network
    /// `reconcile_volume_via_trait`) sets this `false` before its BFS walk so the
    /// thousands of `UpsertEntryV2` / `Delete*` it sends DON'T each walk the
    /// ancestor chain (`propagate_delta_by_id` / `propagate_min_subtree_epoch` /
    /// `propagate_recursive_has_symlinks`). That per-entry propagation is
    /// O(entries × tree-depth) and, on a large delta, wedges the writer for hours.
    /// It's also pure wasted work here: the reconcile's `finish_reconcile` runs
    /// ONE `ComputeAllAggregates` that recomputes EVERY dir's `dir_stats` from the
    /// entries table, overwriting whatever the per-entry propagation produced.
    ///
    /// The reconcile re-enables it (`true`) on EVERY exit path (success, cancel,
    /// empty-root, error) so the subsequent LIVE event loop — which has NO final
    /// aggregate and relies on per-entry propagation — works normally again.
    /// Default is `true`; only the full-reconcile brackets flip it, and the live
    /// `reconcile_subtree` / FSEvents path never touches it.
    ///
    /// Only the ancestor PROPAGATION is suppressed. Entry insert/update/delete,
    /// hardlink dedup, and the new-directory zero-valued `dir_stats` row init all
    /// still run (enrichment needs that row mid-walk; the final aggregate fills it).
    SetDeltaPropagation(bool),
    /// Begin an explicit SQLite transaction.
    /// All subsequent writes are batched until `CommitTransaction`.
    /// Dramatically reduces fsync overhead for bulk operations (replay).
    /// Sent only by [`IndexWriter::begin_transaction`](super::IndexWriter::begin_transaction)'s guard, which the token
    /// enforces: a hand-sent `BEGIN` an early return forgets to close left the
    /// writer inside one for the rest of the process (`handle.rs`).
    BeginTransaction(TransactionToken),
    /// Commit the current explicit transaction. Sent only by the guard.
    CommitTransaction(TransactionToken),
    /// Backfill dir_stats for directories that have entries but no stats row.
    /// Happens after reconciler replay or cold-start replay to catch dirs
    /// created by events that ran after the last full aggregation.
    BackfillMissingDirStats,
    /// Arm the one-shot `dir_stats` ledger-heal latch. Sent once at launch (from
    /// the `resume_or_scan` heal decision) for a DB whose `LEDGER_HEAL_KEY` is
    /// absent. The NEXT successful `ComputeAllAggregates` on this writer — from
    /// whichever flow runs it — then persists the key and disarms the latch, so
    /// every existing install self-heals its drifted aggregates exactly once. A
    /// failed aggregate leaves the latch armed (re-heals next launch). Like
    /// `SetDeltaPropagation`, a control message: no `MutationTracker::bump()`.
    ///
    /// `empty_index`: the DB held no rows at launch, so it has no drift from
    /// before the ledger, only this session's own work. `PayLedgerIfUnpaid` then
    /// marks it paid once the roll-ups settle instead of rebuilding every row
    /// (#1499: 51 s on a first `C:` index). `MarkLedgerUnpaid` drops that, since a
    /// bulk window's suppressed propagation is real debt.
    ArmLedgerHealLatch { empty_index: bool },
    /// Declare the `dir_stats` ledger UNPAID for the duration of a bulk walk:
    /// clear `LEDGER_HEAL_KEY` on disk and arm the heal latch. Sent by
    /// `reconciler::BulkReconcileGuard::begin`, BEFORE any suppressed write, so
    /// the debt is recorded durably from the first one.
    ///
    /// Under suppression every `UpsertEntryV2` / `Delete*` skips its ancestor
    /// walk, and the ONLY thing that makes those ancestors true again is the
    /// walk's terminal `ComputeAllAggregates`. A walk that never gets there
    /// (process death, cancel, error) would otherwise leave ancestors silently
    /// claiming exact sizes over a descendant at `listed_epoch = 0`. The cleared
    /// marker makes the next launch heal; the armed latch lets the terminal
    /// aggregate (or `PayLedgerIfUnpaid`) re-mark it paid in this session.
    MarkLedgerUnpaid,
    /// Pay the ledger IF it's still unpaid: run a full `ComputeAllAggregates`
    /// when the heal latch is armed, and no-op when it isn't. Sent by
    /// `BulkReconcileGuard`'s `Drop`, so an in-process interruption heals right
    /// away instead of waiting for the next launch, while a walk that already
    /// finished (its aggregate disarmed the latch) pays nothing twice.
    PayLedgerIfUnpaid,
    /// Periodic housekeeping: reclaim free pages from deletes/rescans.
    /// Sent by a background timer, not counted in WriterStats.
    IncrementalVacuum,
    /// Periodic housekeeping: TRUNCATE the WAL file once readers permit, so the
    /// post-scan high-water mark doesn't sit on disk indefinitely. Sent by the
    /// same background timer as `IncrementalVacuum`, and also fired explicitly
    /// after a full scan's `ComputeAllAggregates` so the scan-time spike doesn't
    /// wait up to 30 s before being trimmed. Not counted in WriterStats.
    WalCheckpoint,
    /// Emit `DirsUpdated` for the given paths. Enqueued after a batch
    /// of writes so the UI notification fires only after all prior messages
    /// (deletes, upserts, deltas) are committed.
    EmitDirUpdated(Vec<String>),
    /// Shut down the writer thread.
    Shutdown,
}

impl WriteMessage {
    /// The variant's name, for a log line. No `Debug`: that would print a whole
    /// `InsertEntriesV2` batch.
    pub(super) fn kind(&self) -> &'static str {
        match self {
            WriteMessage::InsertEntriesV2(_) => "InsertEntriesV2",
            WriteMessage::InsertSubtreeEntries(_) => "InsertSubtreeEntries",
            WriteMessage::UpsertEntryV2 { .. } => "UpsertEntryV2",
            WriteMessage::MoveEntryV2 { .. } => "MoveEntryV2",
            WriteMessage::SetEntryTags { .. } => "SetEntryTags",
            WriteMessage::StoreTagBatch(_) => "StoreTagBatch",
            WriteMessage::ReadAllTagsAgain => "ReadAllTagsAgain",
            WriteMessage::ResolveThenWrite(_) => "ResolveThenWrite",
            WriteMessage::DeleteEntryById(_) => "DeleteEntryById",
            WriteMessage::DeleteSubtreeById(_) => "DeleteSubtreeById",
            WriteMessage::DeleteDescendantsById(_) => "DeleteDescendantsById",
            WriteMessage::PropagateDeltaById { .. } => "PropagateDeltaById",
            WriteMessage::PropagateMinSubtreeEpoch(_) => "PropagateMinSubtreeEpoch",
            WriteMessage::ComputeAllAggregates { .. } => "ComputeAllAggregates",
            WriteMessage::ComputePartialAggregates { .. } => "ComputePartialAggregates",
            WriteMessage::ComputeSubtreeAggregates { .. } => "ComputeSubtreeAggregates",
            WriteMessage::UpdateLastEventId(_) => "UpdateLastEventId",
            WriteMessage::UpdateMeta { .. } => "UpdateMeta",
            WriteMessage::DeleteMeta(_) => "DeleteMeta",
            WriteMessage::MarkDirsListed { .. } => "MarkDirsListed",
            WriteMessage::MarkDirsUnreadable { .. } => "MarkDirsUnreadable",
            WriteMessage::ClearAbandonedIfDue => "ClearAbandonedIfDue",
            WriteMessage::ClearAbandonedIfArmed => "ClearAbandonedIfArmed",
            WriteMessage::BumpCurrentEpoch => "BumpCurrentEpoch",
            #[cfg(test)]
            WriteMessage::GetEntryCount(_) => "GetEntryCount",
            WriteMessage::Flush(_) => "Flush",
            WriteMessage::TruncateData => "TruncateData",
            WriteMessage::SetDeltaPropagation(_) => "SetDeltaPropagation",
            WriteMessage::BeginTransaction(_) => "BeginTransaction",
            WriteMessage::CommitTransaction(_) => "CommitTransaction",
            WriteMessage::BackfillMissingDirStats => "BackfillMissingDirStats",
            WriteMessage::ArmLedgerHealLatch { .. } => "ArmLedgerHealLatch",
            WriteMessage::MarkLedgerUnpaid => "MarkLedgerUnpaid",
            WriteMessage::PayLedgerIfUnpaid => "PayLedgerIfUnpaid",
            WriteMessage::IncrementalVacuum => "IncrementalVacuum",
            WriteMessage::WalCheckpoint => "WalCheckpoint",
            WriteMessage::EmitDirUpdated(_) => "EmitDirUpdated",
            WriteMessage::Shutdown => "Shutdown",
        }
    }
}

/// Where a `Flush` reply goes: an async waiter's oneshot, or a blocking waiter's
/// channel. The blocking one is a std channel because it has to wait with a
/// timeout, so it can say what it's waiting on.
pub enum FlushReply {
    /// `IndexWriter::flush`'s.
    Async(oneshot::Sender<()>),
    /// `IndexWriter::flush_blocking`'s.
    Blocking(mpsc::SyncSender<()>),
}

impl FlushReply {
    pub(super) fn send(self) {
        // The waiter may have gone (a dropped task, a test's timeout); nothing to tell.
        match self {
            FlushReply::Async(tx) => drop(tx.send(())),
            FlushReply::Blocking(tx) => drop(tx.send(())),
        }
    }
}

impl From<oneshot::Sender<()>> for FlushReply {
    fn from(tx: oneshot::Sender<()>) -> Self {
        FlushReply::Async(tx)
    }
}

/// Proof that a `BeginTransaction` / `CommitTransaction` came from a
/// [`WriterTransaction`](super::WriterTransaction). Constructible only inside `writer`,
/// so a caller can't open a transaction it isn't forced to close.
#[derive(Debug)]
pub struct TransactionToken(pub(super) ());
