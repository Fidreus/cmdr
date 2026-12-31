//! Reporting a long listing's progress while it runs.
//!
//! [`Volume::list_directory`](super::Volume::list_directory) answers once, with
//! every row, and its `on_progress` callback is `Sync` but not `Send`, so it
//! can't ride into the blocking task doing the reading. The reader publishes a
//! running count somewhere shared instead, and [`report_while`] samples it on a
//! timer from the async side that owns the callback. Without it a pane sits on
//! "Opening folder…" for a big listing's whole read.

use std::future::Future;
use std::time::Duration;

use super::ListingProgress;

/// How often a listing that hears from its server all the time says so: the pane's count climbs visibly, and
/// the listing's stall watch (seconds long) always hears of an answer in time.
pub const REPORT_EVERY: Duration = Duration::from_millis(200);

/// Paces the reports of a reader that calls `on_progress` itself, ❌ never one per entry: the callback is a
/// trait object, and a quarter-million-entry folder would pay for every one.
#[derive(Debug)]
pub struct Pace {
    last: crate::rt::time::Instant,
    every: Duration,
}

impl Pace {
    /// The first report is due after `every`.
    #[must_use]
    pub fn of(every: Duration) -> Self {
        Self {
            last: crate::rt::time::now(),
            every,
        }
    }

    /// Whether it's time for the next report, which then counts as made.
    pub fn is_due(&mut self) -> bool {
        let now = crate::rt::time::now();
        let due = now.saturating_duration_since(self.last) >= self.every;
        if due {
            self.last = now;
        }
        due
    }
}

/// Awaits `listing`, handing `on_progress` a `sample()` every `interval` until
/// it lands, and answers what `listing` answered.
///
/// A sample where nothing has come in yet is skipped: the blocking pool may not
/// have picked the reader up, and a zero would render as "Loaded 0 items". With
/// no `on_progress`, it only awaits. The final, exact count is the caller's to
/// report from the rows it got back.
pub async fn report_while<T>(
    listing: impl Future<Output = T>,
    interval: Duration,
    sample: impl Fn() -> ListingProgress,
    on_progress: Option<&(dyn Fn(ListingProgress) + Sync)>,
) -> T {
    let Some(on_progress) = on_progress else {
        return listing.await;
    };
    let mut listing = std::pin::pin!(listing);
    loop {
        tokio::select! {
            // Biased so a listing that finished during the tick answers instead of
            // reporting one more approximate count.
            biased;
            answer = &mut listing => return answer,
            () = crate::rt::time::sleep(interval) => {
                let progress = sample();
                if progress.entries() > 0 || progress.answered > 0 {
                    on_progress(progress);
                }
            }
        }
    }
}
