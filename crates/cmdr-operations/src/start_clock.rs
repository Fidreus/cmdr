//! Debug timing of an operation's start, stage by stage (#1952).
//!
//! A start over a huge selection runs several passes before the first byte moves,
//! and at 200,000 items each one costs seconds. A [`StartClock`] logs one `debug`
//! line per stage: what the stage took and the time since the start began, so a
//! log of a slow start says where the time went without a profiler.
//! `docs/notes/move-start-200k-2026-12-13.md` holds a measured run.

use crate::rt::{Instant, now};

/// One start's stopwatch. Cheap to clone: a clone keeps the start's origin, so the
/// operation's task can carry on the count the command began.
#[derive(Clone)]
pub(crate) struct StartClock {
    what: &'static str,
    began: Instant,
    last: Instant,
}

impl StartClock {
    /// Starts timing `what` (a lowercase phrase like `"move start"`).
    pub(crate) fn new(what: &'static str) -> Self {
        let now = now();
        Self {
            what,
            began: now,
            last: now,
        }
    }

    /// Logs that `stage` ended: its own time, and the time since the start.
    pub(crate) fn lap(&mut self, stage: &str) {
        let now = now();
        let (took, since_start) = (now - self.last, now - self.began);
        log::debug!(
            "{}: {stage} took {took:.1?} ({since_start:.1?} since the start)",
            self.what
        );
        self.last = now;
    }
}
