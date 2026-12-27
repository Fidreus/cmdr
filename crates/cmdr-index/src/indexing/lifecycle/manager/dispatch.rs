//! Which way a volume is brought back in sync: the launch dispatch (`resume_or_scan`), the
//! forced one (`force_rescan`), and the two pure rules they route by. What each way does is in
//! `start.rs`, `phased.rs`, and `network_scan.rs`; a local launch's routing table is
//! `launch_route.rs`.

use super::super::{phases, tag_pass};
use super::phased::PhasedStart;
use super::{IndexManager, launch_route, network_scan};
use crate::indexing::events::{RescanReason, emit_rescan_notification};
use crate::indexing::lifecycle::rescan_request::ScanStartError;
use crate::indexing::reconcile::reconciler;
use crate::indexing::store::IndexStore;
use crate::indexing::volume::IndexVolumeKind;
use crate::indexing::watch::event_loop::ReplayBudget;
use crate::indexing::watch::{branches, watcher};
use crate::indexing::writer::WriteMessage;
use crate::indexing::{deletes, scanner};

/// Which scanner a forced (re)scan must use for a volume of a given kind.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum RescanScanner {
    /// The `Volume`-trait walk from the share/storage root (`start_volume_scan`).
    /// SMB and MTP — there is no local filesystem to walk and no FSEvents journal.
    VolumeTrait,
    /// The guarded walker + FSEvents walk from the volume root (`start_scan`). Local disk only.
    LocalWalker,
}

/// Pure routing for `force_rescan`: pick the scanner by the TYPED volume kind.
///
/// This is the regression anchor for the real-hardware bug where a NAS "Rescan
/// now" ran the local guarded walker over the SMB mount (walking nothing, then
/// falsely marking the index complete). A local-scanner kind (boot disk or a
/// local external drive) maps to `LocalWalker`; a trait-scanned kind (SMB/MTP)
/// maps to `VolumeTrait`. Kept as a separate pure function so the dispatch is
/// unit-testable without an `AppHandle`.
pub(super) fn rescan_scanner_for_kind(kind: IndexVolumeKind) -> RescanScanner {
    if kind.uses_local_scanner() {
        RescanScanner::LocalWalker
    } else {
        RescanScanner::VolumeTrait
    }
}

/// Whether `resume_or_scan`'s local branch should replay the FSEvents journal on
/// launch, rather than (re)scanning.
///
/// **Gate on `has_event_journal()`, NEVER on `stored_event_id.is_some()`** (plan
/// Decision 2). The shared local event loop and scan-completion handler persist
/// `last_event_id` for ANY local-scanner volume, so a completed `LocalExternal`
/// index carries BOTH a stored event id AND `scan_completed_at` — yet an external
/// volume has no `.fseventsd` journal to replay. Gating on the id would route it
/// into an empty/garbage replay of a journal it doesn't have; gating on the kind
/// sends it to a fresh scan (empty DB) or reconcile-in-place (populated DB), the
/// path that (re)starts the live `DriveWatcher`. Only the boot disk (`Local`) has
/// a journal, so only it replays. A future cleanup that collapses this back to an
/// id-based gate silently breaks external drives — keep it kind-based.
///
/// The remaining conditions match the original: replay needs platform support
/// (macOS FSEvents; false on Linux), a completed prior scan, and a positive
/// stored event id. Pure so the gate is unit-testable without an `AppHandle`.
pub(super) fn should_replay_journal(
    kind: IndexVolumeKind,
    supports_event_replay: bool,
    scan_completed: bool,
    stored_event_id: Option<u64>,
) -> bool {
    kind.has_event_journal() && supports_event_replay && scan_completed && stored_event_id.is_some_and(|id| id > 0)
}

impl IndexManager {
    /// Do whatever this volume's own index says it needs at launch: replay its
    /// journal, walk it whole, or hand it to the phase machine.
    ///
    /// This reads the facts and pays for the answer; the answer itself is
    /// [`launch_route`](launch_route::launch_route), where the whole routing table
    /// lives as a table. Everything before the routing call is preparation every
    /// arm needs (the sweep-window seed, the ledger-heal latch), and its PLACEMENT
    /// is constrained: it sits below the `is_trait_scanned` early return, or a
    /// share and a phone get routed into a local phase machine.
    /// A `GroundBeing…` refusal means "not yet": the start waits it out (`wait.rs`).
    pub fn resume_or_scan(&mut self) -> Result<(), ScanStartError> {
        // SMB and MTP volumes have no event journal, so there's nothing to
        // replay: a persisted index loaded Stale on launch (already seeded by
        // `start_indexing_for`) and stays browsable until the user rescans; a
        // never-scanned volume gets a fresh `Volume`-trait scan.
        if self.kind.is_trait_scanned() {
            return self.resume_or_scan_network();
        }

        // Once per manager: a start waiting for its ground to free up comes through here again.
        if !std::mem::replace(&mut self.tag_pass_started, true) {
            tag_pass::start(&self.writer, self.path_space(), &self.work);
        }

        // A drive that is here again gets the ground an earlier session gave up on
        // back, before anything walks. Those marks include every read that failed
        // because the drive was on its way out, and they are invisible to the
        // coverage frontier until something reopens them, so a vanish would
        // otherwise cost this drive that ground until the backoff came round.
        // Cheap by construction: it does nothing unless something is marked
        // (`writer/abandoned_retry.rs`).
        if self.kind == IndexVolumeKind::LocalExternal {
            let _ = self.writer.send(WriteMessage::ClearAbandonedIfArmed);
        }

        let status = self
            .store
            .get_index_status()
            .map_err(|e| format!("Failed to get index status: {e}"))?;
        let stored_event_id = status.last_event_id.as_deref().and_then(|s| s.parse::<u64>().ok());

        // Reload the shallow-`MustScanSubDirs` sweep window AND its coalesced count
        // from disk. Both live in a process-global ledger, so without this a
        // relaunch would hand the next shallow anchor a free full sweep and reset
        // the count to zero — and a once-a-day policy that resets on every launch
        // is not a once-a-day policy. See `reconcile/reconciler/rescan/route.rs`.
        //
        // The window takes the LATER of two facts, which is what makes an
        // interrupted sweep safe: `scan_completed_at` (any full walk FINISHED, and
        // `start_scan` deletes it before walking) and `shallow_sweep_at` (a sweep
        // was TRIGGERED, which survives a walk that never finished).
        let read_conn = self.store.read_conn();
        let sweep_at = IndexStore::get_meta(read_conn, reconciler::SHALLOW_SWEEP_AT_KEY)
            .ok()
            .flatten()
            .and_then(|v| v.parse::<u64>().ok());
        let completed_at = status.scan_completed_at.as_deref().and_then(|s| s.parse::<u64>().ok());
        let coalesced = IndexStore::get_meta(read_conn, reconciler::SHALLOW_COALESCED_KEY)
            .ok()
            .flatten()
            .and_then(|v| v.parse::<u32>().ok())
            .unwrap_or(0);
        reconciler::seed_from_meta(&self.volume_id, sweep_at.max(completed_at), coalesced);

        // Journal replay is gated on the KIND, never on a stored event id (see
        // `should_replay_journal` for the load-bearing why). ❌ No gap pre-check on
        // the id distance: FSEvents ids count every write on the machine, so an
        // hour of compiling reads as "ancient" while the index is nearly current
        // (#751). The replay judges its own cost and trust (purged history, path
        // budget, RAM guard) and falls back to the walk itself. The one launch-time
        // refusal is a journal BEHIND the stored id, which can't serve it at all.
        let last_event_id = stored_event_id.unwrap_or(0);
        let journal_replayable = should_replay_journal(
            self.kind,
            watcher::supports_event_replay(),
            status.scan_completed_at.is_some(),
            stored_event_id,
        );
        let current_id = if journal_replayable {
            self.native_root.as_deref().map_or(0, watcher::current_event_id)
        } else {
            0
        };
        let journal_runs_behind = journal_replayable && launch_route::journal_runs_behind(last_event_id, current_id);

        // One `COUNT(*)` for both questions: whether there are rows, and the
        // replay's cost budget.
        let entry_count = IndexStore::get_entry_count(read_conn).ok();
        let has_rows = entry_count.is_some_and(|count| count > 1);

        // One-shot ledger heal (`indexing/DETAILS.md` § "The dir_stats ledger"): a
        // never-healed DB carries pre-ledger drift, so arm the latch for the next full
        // aggregate (none for an empty index, #1499). EVERY branch below arms; replay
        // ALSO enqueues the heal's `Sql` aggregate (`heal_pending` into `start_replay`).
        let heal_pending = IndexStore::ledger_heal_done(read_conn).is_ok_and(|done| !done);
        if heal_pending {
            let _ = self
                .writer
                .send(WriteMessage::ArmLedgerHealLatch { empty_index: !has_rows });
        }
        let rescan_in_place_interrupted =
            status.scan_completed_at.is_some() && IndexStore::rescan_in_place_noted(read_conn).is_ok_and(|noted| noted);
        let route = launch_route::launch_route(&launch_route::IndexOnDisk {
            scan_completed: status.scan_completed_at.is_some(),
            has_rows,
            has_covered_branches: branches::any_persisted(read_conn),
            journal_replayable,
            journal_runs_behind,
            phased_first_index: phases::phased_first_index(),
            // Read FIRST in the table it feeds, because an index a vanishing drive
            // deleted from can look perfectly finished. ❗ A read that FAILED counts as
            // set: `deletes::marker_reads_as_set` owns that call and says why.
            needs_rebuild: deletes::marker_reads_as_set(IndexStore::index_needs_rebuild(read_conn), &self.volume_id),
            predates_exclusion_policy: has_rows
                && scanner::index_predates_exclusion_policy(read_conn, self.path_space().exclusion_scope().tier()),
            rescan_in_place_interrupted,
        });

        match route {
            launch_route::LaunchRoute::ReplayTheJournal => {
                let gap = current_id.saturating_sub(last_event_id);
                log::info!(
                    target: "cmdr_index::indexing::lifecycle::manager",
                    "Startup: replaying the journal, not walking the drive (last_event_id={last_event_id}, \
                     current={current_id}, machine-wide FSEvents id gap={gap}; the replay bounds its own cost)"
                );
                self.start_replay(last_event_id, heal_pending, ReplayBudget::for_index(entry_count))
            }
            launch_route::LaunchRoute::ScanTheVolume => {
                let trigger = if journal_runs_behind {
                    emit_rescan_notification(
                        self.events.as_ref(),
                        &self.volume_id,
                        RescanReason::JournalGap,
                        format!(
                            "Stored last_event_id={last_event_id} is ahead of the system's current \
                             event_id={current_id}, so the FSEvents journal can't replay from it. \
                             Walking the drive instead."
                        ),
                    );
                    "journal runs behind the stored event id"
                } else if rescan_in_place_interrupted {
                    // Ahead of the journal: a replay would roll past rows the cut-short
                    // rescan never re-listed (`launch_route.rs`).
                    "a rescan in place was cut short"
                } else if status.scan_completed_at.is_some() {
                    // A COMPLETED index with no journal to replay: the walk brings
                    // it current in place (and (re)starts the `DriveWatcher`). This
                    // is the path a `LocalExternal` volume ALWAYS takes, plus every
                    // non-journaled case for the boot disk.
                    "rescan of existing index"
                } else {
                    // Only reachable with the phased-first-index switch off, which
                    // is what "restore the bulk-build path" means.
                    "incomplete previous scan"
                };
                log::info!(target: "cmdr_index::indexing::lifecycle::manager", "Startup: walking '{}' whole ({trigger})", self.volume_id);
                self.start_scan(trigger)
            }
            launch_route::LaunchRoute::CoverInPhases | launch_route::LaunchRoute::RebuildThenCoverInPhases => {
                // Nothing has ever completed here, so the phase machine builds it:
                // the folders this user cares about first, then home, then the rest
                // of the drive, add-only the whole way. ❌ It only REGISTERS the
                // intent — the first walk has to wait for `resume_branch_watch`
                // (`state/startup.rs`), or last session's covered ground comes back
                // watched and never epoch-bumped, rendering as current when nothing
                // verified it.
                log::info!(
                    target: "cmdr_index::indexing::lifecycle::manager",
                    "Startup: covering '{}' in phases (no completed scan on record)",
                    self.volume_id
                );
                self.register_a_phased_start(match route {
                    launch_route::LaunchRoute::RebuildThenCoverInPhases => PhasedStart::RebuildFirst,
                    _ => PhasedStart::KeepTheRows,
                });
                Ok(())
            }
        }
    }

    /// Force a (re)scan of this volume, routed to the RIGHT scanner by the typed
    /// volume kind — exactly as `resume_or_scan` routes the startup scan.
    ///
    /// A trait-scanned volume (SMB/MTP) goes to `start_volume_scan` (the
    /// `Volume`-trait walk from the share/storage root); a `Local` volume goes to
    /// `start_scan` (the guarded walker + FSEvents from `/`). This is the manual-rescan entry
    /// point behind `state::force_scan` / the "Rescan now" menu. Routing by kind
    /// HERE (not unconditionally calling `start_scan`) is what keeps an SMB/MTP
    /// rescan from running the local guarded walker over a network mount — which
    /// walked nothing in ~2 ms and falsely marked the index complete (the
    /// real-hardware "rescan does nothing to the NAS" bug). Classifies by the
    /// typed `kind`, never a volume-id substring.
    pub fn force_rescan(&mut self, scan_trigger: &str) -> Result<(), ScanStartError> {
        match rescan_scanner_for_kind(self.kind) {
            RescanScanner::VolumeTrait => self.start_volume_scan(network_scan::NetworkScanMode::Auto, scan_trigger),
            RescanScanner::LocalWalker => self.cover_or_scan(scan_trigger),
        }
    }
}
