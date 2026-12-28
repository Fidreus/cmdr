//! What a sweep answers: how each record ended ([`SweepTally`]), and the wait for the launch's one
//! ([`SweepHandle`]).

use super::super::sync_primitives::thread;

/// What one sweep did, so the outcome is observable rather than inferred from
/// files that quietly aren't there any more.
///
/// Returned to whoever can wait ([`SweepHandle::wait`]) and logged in one line
/// either way. **Every recorded path lands in exactly one counter**, which is
/// what keeps a silent no-op impossible: the numbers have to add up to what the
/// ledger held.
///
// DEFAULT-OK: all-zero is the truthful state of a sweep that hasn't visited
// anything yet, and it's what a launch with an empty ledger honestly reports.
// The counts are this run's own tallies, not a claim about the disk.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct SweepTally {
    /// Leftovers this sweep removed.
    pub swept: usize,
    /// Records whose file was already gone — the common, healthy case (the temp
    /// landed under its real name before the crash).
    pub already_gone: usize,
    /// Records left for later because their volume isn't reachable yet.
    pub deferred: usize,
    /// Records the sweep refused to act on (a path that isn't one of our
    /// scratch files) or couldn't remove.
    pub left_alone: usize,
    /// Originals an aside put back at their own name, because the replacement
    /// that displaced them never landed.
    pub restored: usize,
    /// Originals kept under a ` (recovered)` name, because something else is
    /// standing where they belong.
    pub recovered: usize,
}

impl SweepTally {
    /// Whether this sweep found anything at all worth saying out loud.
    pub(super) fn is_empty(self) -> bool {
        self == Self::default()
    }

    /// Folds another sweep's counts in, so one launch reports one line.
    pub(super) fn add(&mut self, other: Self) {
        self.swept += other.swept;
        self.already_gone += other.already_gone;
        self.deferred += other.deferred;
        self.left_alone += other.left_alone;
        self.restored += other.restored;
        self.recovered += other.recovered;
    }
}

/// The background sweep a ledger claim started, and the only way to learn
/// that it has finished.
///
/// **The launch path drops it.** Waiting there is the one thing this must never
/// do: a recorded leftover can sit on a Finder-mounted NAS that is no longer
/// answering, and `unlink` on a dead mount blocks for a minute or two, which
/// reads to the user as an app that won't launch. Whoever can afford to wait —
/// a test asserting on what the sweep removed — calls [`SweepHandle::wait`]
/// instead of racing a wall-clock deadline it can only lose under load.
///
/// The handle stays in the signature on every build rather than behind a
/// `cfg(test)`: a function whose shape changes between the app and its tests
/// is a function the tests no longer describe.
#[cfg_attr(
    not(test),
    allow(
        dead_code,
        reason = "the launch path drops the handle; only a caller that can wait joins it"
    )
)]
pub struct SweepHandle(pub(super) Option<thread::JoinHandle<SweepTally>>);

#[cfg_attr(
    not(test),
    allow(
        dead_code,
        reason = "the launch path drops the handle; only a caller that can wait joins it"
    )
)]
impl SweepHandle {
    /// Blocks until the sweep has visited every path the ledger recorded, and
    /// answers what it did.
    ///
    /// ❌ Never call this from a launch path; see the type docs for why.
    pub fn wait(self) -> SweepTally {
        let Some(handle) = self.0 else {
            return SweepTally::default();
        };
        handle.join().unwrap_or_else(|_| {
            log::warn!(target: "copy", "the orphaned-leftover sweep panicked; some leftovers may remain");
            SweepTally::default()
        })
    }
}
