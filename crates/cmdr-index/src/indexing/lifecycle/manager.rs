//! `IndexManager`: central coordinator for the drive indexing system.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use cmdr_fs::app_path::AppPathBuf;
use cmdr_fs::log_private::LogPrivate;
use cmdr_fs::volume::VolumeId;

use super::phases;
use super::signals::VolumeSignals;
use super::steps_ahead::StepsAhead;
use crate::indexing::IndexPathSpace;
use crate::indexing::events::{
    ActivityPhase, DEBUG_STATS, EventSink, IndexDebugStatusResponse, IndexStatusResponse, PhaseRecord, ScanRunKind,
    set_phase_for,
};
use crate::indexing::hold::VolumeWork;
use crate::indexing::scanner;
use crate::indexing::store::IndexStore;
use crate::indexing::volume::IndexVolumeKind;
use crate::indexing::watch::watcher::DriveWatcher;
use crate::indexing::writer::IndexWriter;
use cmdr_fs::ignore_poison::IgnorePoison;

// ── IndexManager ─────────────────────────────────────────────────────

/// Why a start runs, for the two places that answer a pause's restart differently.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum StartCause {
    /// Every start but one: a launch, a user's enable, a reconnect, a recorded
    /// start, a relocation.
    Ordinary,
    /// The space pause's own restart once there's room (`state/space_pause.rs`). The
    /// pause is nobody's request, so the reservation refuses it when the paused key
    /// is gone (a stop landed after the waiter's last look). Past that it's an
    /// ordinary launch: a journaled volume replays, a local one with no replay (an
    /// external drive) walks itself whole, and a share or phone comes back Stale.
    SpacePauseEnded,
}

/// Central coordinator for the drive indexing system.
///
/// Owns the SQLite store (reads), the writer thread (writes), and the scanner handle.
/// Accessed by module-level functions that lock the `INDEXING` static.
pub(crate) struct IndexManager {
    /// Volume ID (for example, "root" for /)
    pub(super) volume_id: VolumeId,
    /// What kind of volume this is, which selects the scan strategy (the guarded
    /// walker + FSEvents for `Local`, the `Volume`-trait scanner with no journal for
    /// `Smb`) and the launch-time freshness. See `IndexVolumeKind`.
    pub(super) kind: IndexVolumeKind,
    /// Where the volume is rooted, as its `Volume` names it: what the index stores and
    /// compares (through `paths::app_text::stored_text`).
    pub(super) volume_root: AppPathBuf,
    /// The root's native crossing, for the local walker, the watcher, and the host's space
    /// and mount answers; `None` for a root no OS opens (`mtp://`, `adb://`).
    pub(super) native_root: Option<PathBuf>,
    /// Whether this volume's filesystem inode is a trustworthy identity, resolved
    /// once at construction (from the volume's `FilesystemKind` for a local
    /// external drive; `true` for the boot disk and trait-scanned volumes). Feeds
    /// the per-scan [`IndexPathSpace`] so a FAT/exFAT drive stores `inode: None`
    /// and its rename pre-pass stays inert. See `filesystem_kind::has_stable_inodes`.
    pub(super) inodes_trustworthy: bool,
    /// SQLite store for reads
    pub(super) store: IndexStore,
    /// Writer handle for sending writes
    pub(super) writer: IndexWriter,
    /// Handle to the active full scan (if running)
    pub(super) scan_handle: Option<scanner::ScanHandle>,
    /// This VOLUME's root work: the SAME stop signal the registry `IndexInstance`
    /// holds, so the two can't disagree, and this manager's share of the hold its
    /// reservation took. Each scan, reconcile, and subtree walk runs on a child of
    /// the stop signal, so stopping one scan (`stop_scan`) leaves the volume able to
    /// start another, while `shutdown` cancels this and everything below it at once.
    /// The share drops with the manager, after `shutdown` on every teardown path,
    /// which is part of what tells a removable-volume stop the volume has been let
    /// go (`hold.rs`).
    pub(super) work: VolumeWork,
    /// FSEvents watcher (started alongside scan, persists after scan completes)
    drive_watcher: Option<DriveWatcher>,
    /// Whether the watcher above covers only what a search walk covered, rather than the
    /// whole volume. The two are mutually exclusive by construction (`plan_branch_watch`
    /// declines when a watcher is already running, and `start_scan` retires the branch
    /// set), so this says which of them is up, never both.
    pub(super) branch_watched: bool,
    /// Whether a branch watch start is in flight off the registry lock
    /// (`manager/branch_watch.rs`), so a second caller doesn't start another.
    /// Shared with the start, which clears it however it ends, and compared by
    /// pointer at install, which is what tells this manager from a successor.
    branch_watch_starting: Arc<AtomicBool>,
    /// The re-arm backoff for a watch the OS ended (`manager/watch_rearm.rs`).
    rearm_backoff: watch_rearm::RearmBackoff,
    /// Live event processing task (runs after reconciliation completes).
    /// Shared with spawned async tasks so they can store the handle.
    live_event_task: Arc<std::sync::Mutex<Option<tokio::task::JoinHandle<()>>>>,
    /// Where this volume's scan and phase reports go.
    pub(super) events: Arc<dyn EventSink>,
    /// Whether a bulk producer owns this volume's ground right now: a full scan
    /// (local or network) or a journal replay, each of which rewrites rows in bulk
    /// rather than one committed change at a time.
    ///
    /// ⚠️ Not "the index has work": that is `phases_have_work`, and this stays
    /// false between a phased run's frontier roots. Every reader cares for the one
    /// reason, that the rows are unstable while it is set: `get_status` reports it
    /// and names `walked_roots`, the SMB and MTP translators BUFFER changes across
    /// the truncate, the verifier is suppressed, `awaits_its_first_scan` refuses to
    /// start a second walk, and `cover_context_for` declines to hand one the same
    /// ground. Shared with the completion handler, which clears it.
    pub(super) ground_in_flux: Arc<AtomicBool>,
    /// This volume's freshness signal — the SAME `Arc` the registry `IndexInstance`
    /// holds. The manager fires its scan transitions (`ScanStarted`,
    /// `ScanCompleted`, `WatcherDied`) through this handle via
    /// `signals::apply_freshness_event_on`, which never locks `INDEX_REGISTRY`. That
    /// is what lets a held-registry caller (`force_scan`, the journal-gap fallback)
    /// drive a scan without self-deadlocking on a registry re-lock. External
    /// (volume-id-only) callers still use `state::apply_freshness_event`.
    pub(super) freshness: Arc<std::sync::Mutex<Option<super::freshness::Freshness>>>,
    /// The running phase machine, when this volume is being covered in pieces
    /// rather than walked whole. Its flags are what every scan entry refuses
    /// against and what `get_status` reports; see `phases::PhaseHandle`.
    pub(super) phases: Option<phases::PhaseHandle>,
    /// Where this volume sits between "the launch route handed it to the phase
    /// machine" and "the machine is running". See [`phased::PendingPhases`]: every
    /// state but `No` counts as WORK, the window off the registry lock included.
    pub(super) pending_phases: PendingPhases,
    /// Calibration for the in-flight scan, captured in `start_scan`: the prior
    /// completed scan's totals (read from meta before truncating) plus the
    /// scanned volume's used bytes (fetched once). A plain field is enough —
    /// `start_scan` is `&mut self` and `get_status` is `&self`. `None` until the
    /// first scan starts; refreshed at the start of every scan.
    pub(super) scan_calibration: Option<ScanCalibration>,
    /// Whether the pass that reads Finder tags is up (`tag_pass.rs`). It ends with `work`.
    tag_pass_started: bool,
}

/// The static, per-scan inputs the frontend needs to pick and drive a scan
/// progress tier. Captured once at scan start (`get_status` reads it back for
/// late-join), so the moving 500 ms progress events carry only live counters.
#[derive(Debug, Clone, Copy)]
pub(super) struct ScanCalibration {
    /// The prior completed scan's persisted totals (tier-1 denominator + ETA
    /// seed), picked for THIS run's kind: same-kind first, then the last scan of
    /// any kind. The two walks differ ~5x, so mixing them ships a wrong ETA.
    pub(super) prior: crate::indexing::store::ScanCalibration,
    /// The scanned volume's used bytes at scan start (tier-2 denominator). `None`
    /// when the space-info fetch failed; never blocks or delays the scan.
    pub(super) volume_used_bytes: Option<u64>,
    /// What kind of run this is. Rides the started event so the frontend states
    /// it, and picks the calibration bucket the completion handler writes into.
    pub(super) run_kind: ScanRunKind,
    /// What the steps after each one took last time on this kind of run, the
    /// remembered half of the overall "~X left". All `None` for a run with no
    /// plan to remember (a phased first index).
    pub(super) steps_ahead: StepsAhead,
}

/// The live scan-progress fields `get_status` surfaces on `IndexStatusResponse`.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
struct LiveScanCounters {
    entries_scanned: u64,
    dirs_found: u64,
    bytes_scanned: u64,
    volume_used_bytes: Option<u64>,
    scan_run_kind: Option<ScanRunKind>,
    prior_total_entries: Option<u64>,
    prior_scan_duration_ms: Option<u64>,
    steps_ahead: StepsAhead,
}

/// Derive the live scan counters for `get_status` from the active scan's progress
/// snapshot and the stashed per-scan calibration. Extracted as a pure function so
/// the snapshot-and-calibration combining is unit-testable without an `AppHandle`
/// (`get_status` itself needs a full `IndexManager`, which the module's testing
/// bar keeps under integration coverage). No active scan → all-zero counters; the
/// `volume_used_bytes` denominator rides the stashed calibration so a mid-scan
/// window reload can still backfill tier-2 progress after missing the started event.
fn live_scan_counters(
    snapshot: Option<scanner::ScanProgressSnapshot>,
    calibration: Option<ScanCalibration>,
) -> LiveScanCounters {
    LiveScanCounters {
        entries_scanned: snapshot.map(|s| s.entries_scanned).unwrap_or(0),
        dirs_found: snapshot.map(|s| s.dirs_found).unwrap_or(0),
        bytes_scanned: snapshot.map(|s| s.bytes_scanned).unwrap_or(0),
        volume_used_bytes: calibration.and_then(|c| c.volume_used_bytes),
        scan_run_kind: calibration.map(|c| c.run_kind),
        prior_total_entries: calibration.and_then(|c| c.prior.total_entries),
        prior_scan_duration_ms: calibration.and_then(|c| c.prior.scan_duration_ms),
        steps_ahead: calibration.map(|c| c.steps_ahead).unwrap_or_default(),
    }
}

/// Whether a LOCAL (re)scan should reconcile in place rather than truncate +
/// rebuild. True only when the index holds rows BEYOND the ROOT sentinel AND the
/// prior scan actually COMPLETED.
///
/// `entry_count > 1`, not `> 0`: `create_tables` → `ensure_root_sentinel` always
/// inserts the ROOT row (id=1), and `TruncateData` re-inserts it, so a
/// never-scanned DB has `entry_count == 1`. A `> 0` predicate would route a
/// brand-new user's FIRST `/` scan to the serial reconcile instead of the fast
/// parallel guarded-walker bulk build.
///
/// `prior_scan_completed` (the completeness gate): reconcile ONLY a previously
/// COMPLETED index (`scan_completed_at` was present at scan start). A partial that
/// never finished (first scan interrupted, or repeated mid-scan quits) takes the
/// fast truncate + parallel guarded-walker rebuild instead. Reason: reconcile's per-dir
/// serial walk plus its add-everything delta is far slower than a parallel bulk
/// rebuild when the existing index is only a small fraction complete — a 4%-complete
/// partial made the app look hung for ~15 min on a real `/`. Reconcile is the right
/// call only when the index is substantially complete (a rescan with a small delta:
/// sizes stay visible, no freelist). A tiny partial is mostly `<dir>` anyway, so
/// keeping it "visible" buys little, and the guarded walker is fast. (LOCAL-only; the network
/// predicate stays unchanged — a NAS rescan is slow, so keeping the partial visible
/// is worth more there, and network partials are small.)
///
/// `predates_policy`: rows written under an older exclusion policy
/// (`scanner::index_predates_exclusion_policy`) are never reconciled over. A
/// reconcile doesn't re-stamp the policy (it can't clear what an older one let
/// in), so the index would stay distrusted, and every launch would route it back
/// here. Only the truncating rebuild re-stamps it.
///
/// Pure so the boundary is unit-testable without an `AppHandle`.
fn local_rescan_reconciles(entry_count: u64, prior_scan_completed: bool, predates_policy: bool) -> bool {
    entry_count > 1 && prior_scan_completed && !predates_policy
}

impl IndexManager {
    /// Create a new IndexManager for a volume of the given kind.
    ///
    /// Opens (or creates) the SQLite database at `db_path`, spawns the writer
    /// thread, and records the volume kind so `resume_or_scan` picks the right scan
    /// strategy. Takes the resolved path rather than resolving it, so nothing here
    /// needs to reach app-owned configuration.
    pub fn new_for_kind(
        volume_id: VolumeId,
        volume_root: AppPathBuf,
        db_path: PathBuf,
        kind: IndexVolumeKind,
        inodes_trustworthy: bool,
        signals: VolumeSignals,
        work: VolumeWork,
    ) -> Result<Self, String> {
        let store = IndexStore::open(&db_path).map_err(|e| format!("Failed to open index store: {e}"))?;

        // Only the search-feeding volume's writer bumps the global
        // `WRITER_GENERATION`. Search is single-volume by construction (D7): it
        // loads exactly one in-memory index off `root`'s (local-disk) DB. An
        // SMB/MTP writer must not invalidate the root search index it doesn't
        // feed, or every NAS/phone change-notify event would thrash a full root
        // search reload. See `writer::WRITER_GENERATION` and `indexing/DETAILS.md`.
        let VolumeSignals { freshness, events } = signals;

        let feeds_search = kind.feeds_search();
        let writer = IndexWriter::spawn_for(&db_path, Arc::clone(&events), feeds_search, volume_id.clone())
            .map_err(|e| format!("Failed to spawn index writer: {e}"))?;

        log::debug!(
            "IndexManager created for volume '{volume_id}' ({kind:?}) at {}",
            LogPrivate::dir_path(&volume_root)
        );

        Ok(Self {
            volume_id,
            kind,
            native_root: crate::indexing::paths::app_text::native_root(&volume_root),
            volume_root,
            inodes_trustworthy,
            store,
            writer,
            scan_handle: None,
            work,
            drive_watcher: None,
            branch_watched: false,
            branch_watch_starting: Arc::new(AtomicBool::new(false)),
            rearm_backoff: watch_rearm::RearmBackoff::default(),
            live_event_task: Arc::new(std::sync::Mutex::new(None)),
            events,
            ground_in_flux: Arc::new(AtomicBool::new(false)),
            freshness,
            phases: None,
            pending_phases: PendingPhases::No,
            scan_calibration: None,
            tag_pass_started: false,
        })
    }

    /// This volume's path space: pass-through for the `/`-rooted boot disk,
    /// mount-relative strip for a mount-rooted drive, carrying its inode-trust fact.
    ///
    /// The one place it's derived, so the scan, the replay + live loops, and the
    /// per-navigation verifier can't drift on where this volume is rooted.
    pub(super) fn path_space(&self) -> IndexPathSpace {
        IndexPathSpace::for_volume(self.kind, &self.volume_root, self.inodes_trustworthy)
    }

    /// Whether a filesystem watcher is up for this volume, over the whole volume
    /// or over the branches a search walked.
    #[cfg(test)]
    pub(super) fn is_watching(&self) -> bool {
        self.drive_watcher.is_some()
    }

    /// Stop the active full scan and watcher.
    ///
    /// ⚠️ The ground the scan holds is released by the walk's own ending, not
    /// here: cancelling is a request, and the walk thread keeps writing until it
    /// notices. A scan started in that window would truncate under rows still
    /// being inserted, which is the one thing the claim exists to prevent.
    #[cfg(test)]
    pub fn stop_scan(&mut self) {
        if let Some(mut watcher) = self.end_the_scan() {
            watcher.stop();
        }
        // Stopping a SCAN must not silently retire a branch watch that was never
        // part of it. A volume with walk-covered branches gets its watcher back
        // here; one whose scan just stopped has no branches (the scan retired
        // them), so this is a no-op there.
        self.ensure_branch_watch(false);
    }

    /// The part of stopping a scan that's safe under the registry lock (the
    /// test-only `stop_scan` runs all of it, on a manager a test owns). Hands back the watcher it took down, because STOPPING one blocks: it
    /// joins the FSEvents run-loop thread, which unregisters with `fseventsd`.
    /// `state::stop_scan` stops it and restarts the branch watch off the lock.
    #[must_use = "the watcher is still running until somebody stops it"]
    pub(in crate::indexing::lifecycle) fn end_the_scan(&mut self) -> Option<DriveWatcher> {
        set_phase_for(self.events.as_ref(), &self.volume_id, ActivityPhase::Idle, "stopped");

        // A volume covered in phases has no `ScanHandle` to cancel; stopping it is
        // stopping the machine. Covered ground stays covered and watched.
        self.stop_phases();

        if let Some(ref handle) = self.scan_handle {
            handle.cancel();
        }
        self.scan_handle = None;
        self.ground_in_flux.store(false, Ordering::Relaxed);
        DEBUG_STATS.reset();
        self.retire_the_watcher()
    }

    /// Take this volume's watcher and live loop down, handing the watcher back to
    /// be stopped off the lock. The loop's abort is immediate.
    #[must_use = "the watcher is still running until somebody stops it"]
    fn retire_the_watcher(&mut self) -> Option<DriveWatcher> {
        self.branch_watched = false;
        if let Some(task) = self.live_event_task.lock_ignore_poison().take() {
            task.abort();
        }
        self.drive_watcher.take()
    }

    /// Get the current index status.
    pub fn get_status(&self) -> Result<IndexStatusResponse, String> {
        let index_status = self
            .store
            .get_index_status()
            .map_err(|e| format!("Failed to get index status: {e}"))?;

        let db_file_size = self.store.db_file_size().ok();

        // A phased run has no `ScanHandle`; its counters live on the machine, and
        // its reported `scanning` is "the machine has work", never "a walk is running right
        // now" (which goes false between frontier roots, 50-150 times a phase).
        let snap = self
            .scan_handle
            .as_ref()
            .map(|h| h.progress.snapshot())
            .or_else(|| self.phases.as_ref().map(|phases| phases.progress().snapshot()));
        let counters = live_scan_counters(snap, self.scan_calibration);
        let scanning = self.ground_in_flux.load(Ordering::Relaxed) || self.phases_have_work();

        // What the walker holds right now. A whole-volume run holds the volume
        // root (the same ground it announced at start), a phased one holds the
        // frontier root it is on, and neither holds anything between walks. The
        // events are what a live frontend follows; this answers the same question
        // for one that just reloaded.
        let walked_roots = match self.phases.as_ref() {
            Some(phases) if phases.has_work() => phases.walked_roots(),
            _ if self.ground_in_flux.load(Ordering::Relaxed) => {
                vec![crate::indexing::paths::app_text::stored_text(&self.volume_root).into_owned()]
            }
            _ => Vec::new(),
        };

        Ok(IndexStatusResponse {
            initialized: true,
            scanning,
            covered_in_phases: self.phases_have_work(),
            walked_roots,
            // Same question again, for the header rather than the hourglass:
            // which phase is running. Read only while the machine has work, so a
            // finished run reports nothing rather than the phase it ended on.
            coverage_phase: self
                .phases
                .as_ref()
                .filter(|phases| phases.has_work())
                .and_then(|phases| phases.coverage_phase()),
            entries_scanned: counters.entries_scanned,
            dirs_found: counters.dirs_found,
            bytes_scanned: counters.bytes_scanned,
            index_status: Some(index_status),
            db_file_size,
            volume_used_bytes: counters.volume_used_bytes,
            scan_run_kind: counters.scan_run_kind,
            prior_total_entries: counters.prior_total_entries,
            prior_scan_duration_ms: counters.prior_scan_duration_ms,
            left_after_find_files_ms: counters.steps_ahead.after_find_files_ms,
            left_after_save_ms: counters.steps_ahead.after_save_ms,
            left_after_compute_ms: counters.steps_ahead.after_compute_ms,
            left_after_catch_up_ms: counters.steps_ahead.after_catch_up_ms,
        })
    }

    /// Get extended debug status including live DB counts and event stats.
    pub fn get_debug_status(&self) -> Result<IndexDebugStatusResponse, String> {
        let base = self.get_status()?;
        let conn = self.store.read_conn();

        let live_entry_count = IndexStore::get_entry_count(conn).ok();
        let live_dir_count = IndexStore::get_dir_count(conn).ok();
        let dirs_with_stats = IndexStore::get_dirs_with_stats_count(conn).ok();

        let recent_must_scan_paths = DEBUG_STATS
            .recent_must_scan_paths
            .lock()
            .map(|p| p.clone())
            .unwrap_or_default();

        let (activity_phase, phase_started_at, phase_duration_ms, phase_history) = Self::read_phase_timeline();

        let db_main_size = self.store.db_main_size().ok();
        let db_wal_size = self.store.db_wal_size().ok();
        let (db_page_count, db_freelist_count) = IndexStore::db_page_stats(conn)
            .map(|(p, f)| (Some(p), Some(f)))
            .unwrap_or((None, None));

        Ok(IndexDebugStatusResponse {
            base,
            watcher_active: DEBUG_STATS.watcher_active.load(Ordering::Relaxed),
            live_event_count: DEBUG_STATS.live_event_count.load(Ordering::Relaxed),
            must_scan_count: DEBUG_STATS.must_scan_sub_dirs_count.load(Ordering::Relaxed),
            must_scan_rescans_completed: DEBUG_STATS.must_scan_rescans_completed.load(Ordering::Relaxed),
            live_entry_count,
            live_dir_count,
            dirs_with_stats,
            recent_must_scan_paths,
            activity_phase,
            phase_started_at,
            phase_duration_ms,
            phase_history,
            verifying: DEBUG_STATS.verifying.load(Ordering::Relaxed),
            verify_declined_dirs: DEBUG_STATS.verify_declined_dirs.load(Ordering::Relaxed),
            verify_truncated_dirs: DEBUG_STATS.verify_truncated_dirs.load(Ordering::Relaxed),
            reconcile_budget_subtrees: DEBUG_STATS.reconcile_budget_subtrees.load(Ordering::Relaxed),
            reconcile_budget_skipped_dirs: DEBUG_STATS.reconcile_budget_skipped_dirs.load(Ordering::Relaxed),
            db_main_size,
            db_wal_size,
            db_page_count,
            db_freelist_count,
        })
    }

    /// Read the current phase timeline from DebugStats.
    pub(crate) fn read_phase_timeline() -> (ActivityPhase, String, u64, Vec<PhaseRecord>) {
        let history = DEBUG_STATS.phase_history.lock().map(|h| h.clone()).unwrap_or_default();

        let (activity_phase, phase_started_at) = history
            .last()
            .map(|r| (r.phase.clone(), r.started_at.clone()))
            .unwrap_or((ActivityPhase::Idle, String::new()));

        let phase_duration_ms = DEBUG_STATS
            .phase_started
            .lock()
            .ok()
            .and_then(|s| s.map(|i| i.elapsed().as_millis() as u64))
            .unwrap_or(0);

        (activity_phase, phase_started_at, phase_duration_ms, history)
    }

    /// Return the DB file path for this index.
    pub fn db_path(&self) -> &Path {
        self.store.db_path()
    }

    /// Shut down gracefully: stop the watcher (closes the channel sender) → wait for the event
    /// loop to drain its final batch and send `UpdateLastEventId`, so the next start has it →
    /// shut down the writer. `Idle` goes out twice: at once, and as this life's LAST word,
    /// since the drain can still report steps (`DETAILS.md` § "A stopped volume says nothing more").
    pub fn shutdown(&mut self) {
        // 1. Cancel everything running for this volume, every child operation included.
        //    Unlike `stop_scan`, this is terminal: no later scan starts here.
        self.work.cancel.cancel();
        self.stop_phases();
        self.scan_handle = None;
        self.ground_in_flux.store(false, Ordering::Relaxed);
        set_phase_for(self.events.as_ref(), &self.volume_id, ActivityPhase::Idle, "shutdown");

        // 2. Stop the watcher. Dropping the sender closes the channel, which causes event_rx.recv() to
        //    return None in the event loop.
        if let Some(ref mut watcher) = self.drive_watcher {
            watcher.stop();
        }
        self.drive_watcher = None;
        self.branch_watched = false;

        // 3. Wait for the event loop to drain (process final batch + UpdateLastEventId). Use block_in_place
        //    so we can .await the join handle without blocking the tokio runtime thread pool.
        let task = self.live_event_task.lock_ignore_poison().take();
        if let Some(task) = task {
            tokio::task::block_in_place(|| {
                crate::indexing::host::runtime::block_on(async {
                    match tokio::time::timeout(Duration::from_secs(5), task).await {
                        Ok(Ok(())) => log::debug!("Live event loop drained successfully"),
                        Ok(Err(e)) => log::debug!("Live event loop task error: {e}"),
                        Err(_) => log::warn!("Live event loop drain timed out after 5s"),
                    }
                });
            });
        }

        // 4. Now shut down the writer (all final writes have been queued)
        self.writer.shutdown();
        set_phase_for(self.events.as_ref(), &self.volume_id, ActivityPhase::Idle, "shut down");

        log::info!("IndexManager: shut down for volume '{}'", self.volume_id);
    }
}

mod branch_watch;
mod dispatch;
mod launch_route;
mod network_scan;
mod phased;
mod registry_rescan;
mod root;
mod start;
mod wait;
mod watch_rearm;

pub(in crate::indexing) use branch_watch::BranchWatchStart;

pub(in crate::indexing::lifecycle) use phased::{PendingPhases, PhaseResume};
pub(in crate::indexing::lifecycle) use registry_rescan::after_live_loop;
pub(in crate::indexing) use registry_rescan::perform_registry_rescan;

#[cfg(test)]
mod tests;
