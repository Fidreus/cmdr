//! The values a scan takes and hands back: its configuration, the live progress counters and
//! the entries a listener receives, the handle that stops it, and what it came to.

use super::error::ScanError;
use super::heartbeat::WalkHeartbeat;
use crate::indexing::IndexPathSpace;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use tokio_util::sync::CancellationToken;

/// One entry a walk discovered, in the shape a live consumer needs it.
///
/// Search matches on these while the walk is still running, which is the whole
/// point of Decision 3: the scan is owned by `indexing/` and the matching stays
/// in `search/`, connected by a batched channel, so no matcher ever has to live
/// inside this crate.
///
/// Sizes are the entry's OWN, before hardlink dedup: dedup exists to keep the
/// stored recursive sums honest, and a result row showing a hardlinked file as
/// 0 bytes would just be wrong.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CoveredEntry {
    /// Absolute path, in the same space the walk was asked about.
    pub path: PathBuf,
    /// Whether it's a directory.
    pub is_directory: bool,
    /// Whether it's a symlink (never followed).
    pub is_symlink: bool,
    /// Apparent size in bytes, or `None` when it couldn't be read.
    pub logical_size: Option<u64>,
    /// Bytes actually occupied on disk, or `None` when it couldn't be read.
    pub physical_size: Option<u64>,
    /// Last-modified time, seconds since the Unix epoch.
    pub modified_at: Option<u64>,
}

/// Where a walk sends the entries it discovers, one crossing per batch.
///
/// Bounded on purpose: a consumer that falls behind slows the walk down instead
/// of letting an unbounded queue grow to the size of the subtree.
pub(in crate::indexing) type EntrySender = std::sync::mpsc::SyncSender<Vec<CoveredEntry>>;

/// Who is watching a walk happen, as it happens.
///
/// ❌ Both halves or neither, which is why they travel as one value rather than
/// two `Option`s a caller can half-fill. A walk with rows but no pulse fills a
/// search's list under "0 folders scanned", and a SECOND run waiting on that
/// ground reads the unmoving zero as a stall and gives up on a walk that is
/// working (`search/execute/live_run.rs`'s `OTHER_WALK_STALL`).
///
/// It lives beside the two primitives it pairs rather than beside either walk
/// that takes one: the parallel walker and the serial reconcile both report
/// through it, and homing it in one of them would make the other depend on its
/// insides.
pub(in crate::indexing) struct LiveWalk<'a> {
    /// Where the rows a walk CREATES go, one crossing per batch.
    pub emit: &'a EntrySender,
    /// One [`WalkHeartbeat::entering`] per directory read — the only thing a
    /// consumer can measure progress by, because a batch fills at
    /// [`BATCH_SIZE`](ScanConfig::batch_size) entries or not at all.
    pub heartbeat: &'a WalkHeartbeat,
}

/// Configuration for a scan operation.
pub struct ScanConfig {
    /// Root path to scan from.
    pub root: PathBuf,
    /// Batch size for sending entries to the writer.
    pub batch_size: usize,
    /// Number of walker worker threads (0 = auto-detect).
    pub num_threads: usize,
    /// The scanned volume's path space: where it's rooted (which selects the
    /// per-child exclusion tier) and whether its inodes are a trustworthy identity.
    /// `boot_disk` for the `/`-rooted scan (keeps it off `/Volumes/`, system trees);
    /// `mount_rooted` for an external drive scan rooted at `/Volumes/X` (skips only
    /// junk basenames, else it would exclude its own subtree and falsely complete
    /// empty). `pub(crate)` because `IndexPathSpace` is a crate-internal type and
    /// `ScanConfig` is only built in-crate.
    pub(crate) space: IndexPathSpace,
}

impl Default for ScanConfig {
    fn default() -> Self {
        Self {
            root: PathBuf::from("/"),
            batch_size: 2000,
            num_threads: 0,
            space: IndexPathSpace::root(),
        }
    }
}

/// Progress counters for an active scan. Atomically updated by the scan thread.
pub struct ScanProgress {
    /// Files and directories recorded so far.
    pub entries_scanned: Arc<AtomicU64>,
    /// Directories among them, the tier-1 progress numerator.
    pub dirs_found: Arc<AtomicU64>,
    /// Resolved post-dedup physical bytes seen so far. Each entry contributes its
    /// `physical_size.unwrap_or(0)` after hardlink dedup, so the live numerator
    /// follows the exact same rules as the stored physical-size sums (directories,
    /// symlinks, and second+ hardlinks contribute 0).
    pub bytes_scanned: Arc<AtomicU64>,
    /// Directory reads started so far, and the one being read now. A whole-volume
    /// walk (fresh or in place) moves it once per directory, so the scan pulse
    /// (`lifecycle/scan_pulse.rs`) can name where a long walk sits. A cover walk
    /// reports through its own `WalkHeartbeat` instead and leaves this one still.
    pub(crate) walk: WalkHeartbeat,
    /// What a rescan in place changed so far, per directory diffed. Stays zero on a
    /// fresh scan, which only adds.
    pub(crate) changes: ChangeTally,
}

/// Rows a rescan in place added, removed, and updated so far. Moved once per
/// directory diff, ❌ never per entry.
#[derive(Clone, Debug, Default)]
pub(crate) struct ChangeTally {
    pub(crate) added: Arc<AtomicU64>,
    pub(crate) removed: Arc<AtomicU64>,
    pub(crate) updated: Arc<AtomicU64>,
}

impl ChangeTally {
    /// Count one directory's diff.
    pub(crate) fn record(&self, added: u64, removed: u64, updated: u64) {
        self.added.fetch_add(added, Ordering::Relaxed);
        self.removed.fetch_add(removed, Ordering::Relaxed);
        self.updated.fetch_add(updated, Ordering::Relaxed);
    }

    /// `(added, removed, updated)` so far.
    pub(crate) fn totals(&self) -> (u64, u64, u64) {
        (
            self.added.load(Ordering::Relaxed),
            self.removed.load(Ordering::Relaxed),
            self.updated.load(Ordering::Relaxed),
        )
    }
}

/// A point-in-time read of an active scan's progress counters.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ScanProgressSnapshot {
    pub entries_scanned: u64,
    pub dirs_found: u64,
    pub bytes_scanned: u64,
}

impl Default for ScanProgress {
    fn default() -> Self {
        Self::new()
    }
}

impl ScanProgress {
    /// A fresh set of counters for one scan.
    pub fn new() -> Self {
        Self {
            entries_scanned: Arc::new(AtomicU64::new(0)),
            dirs_found: Arc::new(AtomicU64::new(0)),
            bytes_scanned: Arc::new(AtomicU64::new(0)),
            walk: WalkHeartbeat::new(),
            changes: ChangeTally::default(),
        }
    }

    /// Read current progress snapshot.
    pub fn snapshot(&self) -> ScanProgressSnapshot {
        ScanProgressSnapshot {
            entries_scanned: self.entries_scanned.load(Ordering::Relaxed),
            dirs_found: self.dirs_found.load(Ordering::Relaxed),
            bytes_scanned: self.bytes_scanned.load(Ordering::Relaxed),
        }
    }
}

/// Handle returned by `scan_volume` for progress tracking and cancellation.
pub struct ScanHandle {
    pub progress: Arc<ScanProgress>,
    pub(super) cancel: CancellationToken,
}

impl ScanHandle {
    /// Build a handle around an existing progress + cancel pair. Used by the
    /// `Volume`-trait scanner (`network_scanner`), which owns the walk itself and
    /// just needs the manager-facing progress/cancel surface.
    pub(crate) fn new(progress: Arc<ScanProgress>, cancel: CancellationToken) -> Self {
        Self { progress, cancel }
    }

    /// Signal the scan to stop. Already-written data remains in the DB.
    pub fn cancel(&self) {
        self.cancel.cancel();
    }
}

/// What a walk covered. Reaching a caller as `Ok` means the walk ran to the END:
/// a cancelled walk's partial totals arrive inside
/// [`ScanError::Cancelled`] instead, so no caller can treat
/// a partial as a completion by forgetting to check a flag.
#[derive(Debug, Clone)]
pub struct ScanSummary {
    pub total_entries: u64,
    pub total_dirs: u64,
    /// Resolved post-dedup physical bytes the scan summed (the final value of the
    /// `bytes_scanned` counter). Apples-to-apples with the stored physical-size sums.
    pub total_physical_bytes: u64,
    pub duration_ms: u64,
}

/// Everything [`run_scan`](super::run_scan) produced, INCLUDING whether the walk ran to the end.
///
/// Internal on purpose: the write sequences that follow a walk (stamping listed
/// dirs, the subtree aggregate) need the ids and the epoch on the cancel path
/// too, so the cancelled/completed split only becomes a `Result` at the public
/// entry points, via [`ScanOutcome::into_result`].
#[derive(Debug)]
pub(super) struct ScanOutcome {
    pub(super) summary: ScanSummary,
    /// True when the scan's token fired before the walk ended.
    pub(super) cancelled: bool,
    /// True when the drive was no longer in the host's mount table by the end of
    /// the walk, so nothing this walk read or failed to read says anything about
    /// what is on it.
    pub(super) drive_left: bool,
    pub(super) root_id: i64,
}

impl ScanOutcome {
    /// The caller-facing answer: totals for a finished walk, the typed
    /// cancellation for a stopped one, and the vanish ahead of both.
    ///
    /// ⚠️ **A drive that left outranks a cancel.** Both stop the walk short, but a
    /// cancelled walk's rows are real and a vanished one's reads are not, and only
    /// the vanish must stop every completion claim downstream
    /// (`lifecycle/scan_completion.rs`).
    pub(super) fn into_result(self) -> Result<ScanSummary, ScanError> {
        if self.drive_left {
            Err(ScanError::RootUnlistable)
        } else if self.cancelled {
            Err(ScanError::Cancelled(self.summary))
        } else {
            Ok(self.summary)
        }
    }
}
