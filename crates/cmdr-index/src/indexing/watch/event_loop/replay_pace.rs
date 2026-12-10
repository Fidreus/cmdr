//! Whether a running replay will finish before the walk that could replace it.
//!
//! The cost budget (`replay_cost.rs`) caps what a replay may SPEND. This asks a
//! second question every [`PACE_CHECK_EVERY`]: at the pace the replay is going
//! now, will it take longer to finish than a rescan in place of this volume has
//! taken lately? If it clearly will, twice in a row, the walk is the faster way
//! to a current index, so the replay hands over to it.
//!
//! **Progress is measured through the EVENT-ID space**, from the stored position
//! to the journal's current id at launch, ❌ never as events against the id gap.
//! FSEvents ids are machine-wide, so the gap wildly overstates this volume's
//! events (2026-12-07: a 171.7 M-id gap delivered ~1.1 M events), and an event
//! count against it would read as hopeless. The id of the last PROCESSED event
//! is the position, so the ingestion backlog (delivered, not yet processed) is
//! still ahead of it and counts as remaining work without any conversion.
//!
//! **Sunk time doesn't count**: the remaining replay is compared against the
//! WHOLE walk, since switching throws away nothing the walk would reuse.
//!
//! Pure over an injected `now`; `watch/DETAILS.md` § "Replay pace" has the why.

use std::time::{Duration, Instant};

/// How often the pace is judged.
pub(super) const PACE_CHECK_EVERY: Duration = Duration::from_secs(15);

/// How much longer than the walk the remaining replay must look before it counts
/// against the replay. Headroom for a walk that runs slower than its history.
pub(super) const PACE_SWITCH_RATIO: f64 = 1.25;

/// Consecutive losing checks before the replay hands over, so one dense stretch
/// of journal doesn't throw away a replay that would have sped up.
pub(super) const PACE_STRIKES_TO_SWITCH: u8 = 2;

/// Completed walks a volume needs on record before the pace is judged: one is
/// enough (David's call, 2026-12-07), since even one walk beats the bare cost
/// budget's guess, and the 1.25× headroom covers a walk slower than its history.
pub(in crate::indexing) const PACE_MIN_WALK_SAMPLES: usize = 1;

/// The typical rescan in place of this volume: the mean of its recorded walks
/// (up to the last 10), or `None` with none on record.
pub(in crate::indexing) fn walk_estimate(history_ms: &[u64]) -> Option<Duration> {
    if history_ms.len() < PACE_MIN_WALK_SAMPLES {
        return None;
    }
    let total: u128 = history_ms.iter().map(|&ms| u128::from(ms)).sum();
    let mean = total / history_ms.len() as u128;
    Some(Duration::from_millis(u64::try_from(mean).unwrap_or(u64::MAX)))
}

/// What a replay's pace is judged against, decided at launch.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::indexing) struct PacePlan {
    /// The journal's current id when the replay started: where its history ends.
    pub target_event_id: u64,
    /// How long a rescan in place of this volume typically takes.
    pub walk_estimate: Duration,
}

impl PacePlan {
    /// The plan for a replay from `since_event_id`, or `None` when there's
    /// nothing to judge by: a target that isn't ahead of the position, or too
    /// little walk history (the cost budget alone bounds the replay then).
    pub(in crate::indexing) fn new(since_event_id: u64, target_event_id: u64, walk_history_ms: &[u64]) -> Option<Self> {
        if target_event_id <= since_event_id {
            return None;
        }
        Some(Self {
            target_event_id,
            walk_estimate: walk_estimate(walk_history_ms)?,
        })
    }
}

/// What one check decided.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum PaceVerdict {
    /// Keep replaying.
    KeepGoing,
    /// The walk is the faster way to a current index.
    SwitchToWalk,
}

/// One check's numbers, for the log line and the fallback's details.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct PaceCheck {
    /// How far through the id space the processed events are, 0–1.
    pub fraction: f64,
    /// The remaining replay at the last window's pace; `None` when that window
    /// made no progress at all, which is as long as it gets.
    pub remaining: Option<Duration>,
    pub walk_estimate: Duration,
    /// Losing checks in a row, this one included.
    pub strikes: u8,
    pub verdict: PaceVerdict,
}

/// The running judgment for one replay.
#[derive(Debug)]
pub(super) struct ReplayPace {
    since: u64,
    plan: PacePlan,
    last_at: Instant,
    last_id: u64,
    strikes: u8,
}

impl ReplayPace {
    /// Start judging a replay from `since_event_id` that started at `now`.
    pub(super) fn start(plan: PacePlan, since_event_id: u64, now: Instant) -> Self {
        Self {
            since: since_event_id,
            plan,
            last_at: now,
            last_id: since_event_id,
            strikes: 0,
        }
    }

    /// The check due at `now`, if one is, given the id of the last event the
    /// replay processed.
    pub(super) fn check(&mut self, now: Instant, processed_id: u64) -> Option<PaceCheck> {
        let window = now.saturating_duration_since(self.last_at);
        if window < PACE_CHECK_EVERY {
            return None;
        }
        let span = (self.plan.target_event_id - self.since) as f64;
        let fraction_of = |id: u64| (id.saturating_sub(self.since) as f64 / span).min(1.0);
        let fraction = fraction_of(processed_id);
        let rate = (fraction - fraction_of(self.last_id)).max(0.0) / window.as_secs_f64();
        let remaining = if fraction >= 1.0 {
            Some(Duration::ZERO)
        } else if rate > 0.0 {
            // `try_`: a crawl (a long window across a sleep) can overflow `Duration`, which would
            // panic; an estimate too big to hold is losing anyway.
            Duration::try_from_secs_f64((1.0 - fraction) / rate).ok()
        } else {
            None
        };
        let limit = self.plan.walk_estimate.mul_f64(PACE_SWITCH_RATIO);
        let losing = remaining.is_none_or(|remaining| remaining > limit);
        self.strikes = if losing { self.strikes.saturating_add(1) } else { 0 };
        self.last_at = now;
        self.last_id = processed_id.max(self.last_id);
        Some(PaceCheck {
            fraction,
            remaining,
            walk_estimate: self.plan.walk_estimate,
            strikes: self.strikes,
            verdict: if self.strikes >= PACE_STRIKES_TO_SWITCH {
                PaceVerdict::SwitchToWalk
            } else {
                PaceVerdict::KeepGoing
            },
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SINCE: u64 = 1_000_000;
    const SPAN: u64 = 100_000_000;

    fn plan(walk_secs: u64) -> PacePlan {
        PacePlan {
            target_event_id: SINCE + SPAN,
            walk_estimate: Duration::from_secs(walk_secs),
        }
    }

    /// The id `percent` of the way through the span.
    fn at(percent: f64) -> u64 {
        SINCE + (SPAN as f64 * percent / 100.0) as u64
    }

    fn secs(s: u64) -> Duration {
        Duration::from_secs(s)
    }

    fn assert_close(remaining: Option<Duration>, expected_secs: u64) {
        let remaining = remaining.expect("some progress, so a finite remaining time");
        assert!(
            (remaining.as_secs_f64() - expected_secs as f64).abs() < 0.01,
            "{remaining:?} is not ~{expected_secs}s"
        );
    }

    #[test]
    fn the_walk_estimate_is_the_mean_of_one_or_more_walks() {
        assert_eq!(walk_estimate(&[]), None, "no walk on record, no estimate");
        assert_eq!(walk_estimate(&[400_000]), Some(Duration::from_millis(400_000)));
        assert_eq!(
            walk_estimate(&[622_000, 238_000, 400_000]),
            Some(Duration::from_millis(420_000))
        );
        assert_eq!(
            walk_estimate(&[u64::MAX, u64::MAX]),
            Some(Duration::from_millis(u64::MAX)),
            "the sum can't overflow"
        );
    }

    #[test]
    fn no_plan_without_history_or_without_an_id_span() {
        assert_eq!(PacePlan::new(SINCE, SINCE + SPAN, &[]), None);
        assert!(
            PacePlan::new(SINCE, SINCE + SPAN, &[1]).is_some(),
            "one walk is a history"
        );
        assert_eq!(PacePlan::new(SINCE, SINCE, &[1, 2, 3]), None);
        assert_eq!(PacePlan::new(SINCE, SINCE - 1, &[1, 2, 3]), None);
        assert!(PacePlan::new(SINCE, SINCE + SPAN, &[1, 2, 3]).is_some());
    }

    #[test]
    fn a_crawl_too_slow_for_a_duration_is_losing_not_a_panic() {
        // Regression: `Duration::from_secs_f64` panics past `u64::MAX` seconds. One event id of
        // progress across the widest id span, over a window as long as a `Duration` holds.
        let start = Instant::now();
        let plan = PacePlan::new(0, u64::MAX, &[400_000; 3]).expect("a plan");
        let mut pace = ReplayPace::start(plan, 0, start);
        let check = pace
            .check(start + Duration::from_secs(u64::MAX / 4), 1)
            .expect("past the window");
        assert_eq!(check.remaining, None);
        assert_eq!(check.strikes, 1, "an estimate too big to hold counts as losing");
    }

    #[test]
    fn nothing_is_judged_before_fifteen_seconds() {
        let start = Instant::now();
        let mut pace = ReplayPace::start(plan(400), SINCE, start);
        assert_eq!(pace.check(start + secs(14), at(1.0)), None);
        assert!(pace.check(start + PACE_CHECK_EVERY, at(1.0)).is_some());
        assert_eq!(
            pace.check(start + PACE_CHECK_EVERY + secs(10), at(2.0)),
            None,
            "the next check waits a whole interval after the last"
        );
    }

    #[test]
    fn a_replay_that_will_finish_well_before_the_walk_keeps_going() {
        let start = Instant::now();
        let mut pace = ReplayPace::start(plan(400), SINCE, start);
        // 10% in 15 s: 135 s to go against a 400 s walk.
        let check = pace.check(start + secs(15), at(10.0)).expect("due");
        assert!((check.fraction - 0.1).abs() < 1e-9);
        assert_close(check.remaining, 135);
        assert_eq!(check.verdict, PaceVerdict::KeepGoing);
        assert_eq!(check.strikes, 0);
    }

    #[test]
    fn a_slow_replay_switches_only_on_the_second_losing_check() {
        let start = Instant::now();
        let mut pace = ReplayPace::start(plan(400), SINCE, start);
        // 1% per 15 s: ~1,485 s to go, past 1.25 × 400 s.
        let first = pace.check(start + secs(15), at(1.0)).expect("due");
        assert_eq!(first.strikes, 1);
        assert_eq!(first.verdict, PaceVerdict::KeepGoing, "one losing check isn't enough");
        let second = pace.check(start + secs(30), at(2.0)).expect("due");
        assert_eq!(second.verdict, PaceVerdict::SwitchToWalk);
    }

    #[test]
    fn a_winning_check_between_two_losing_ones_resets_the_count() {
        let start = Instant::now();
        let mut pace = ReplayPace::start(plan(400), SINCE, start);
        assert_eq!(pace.check(start + secs(15), at(1.0)).expect("due").strikes, 1);
        // A sparse stretch: 30% more in 15 s.
        let fast = pace.check(start + secs(30), at(31.0)).expect("due");
        assert_eq!((fast.strikes, fast.verdict), (0, PaceVerdict::KeepGoing));
        let slow = pace.check(start + secs(45), at(32.0)).expect("due");
        assert_eq!((slow.strikes, slow.verdict), (1, PaceVerdict::KeepGoing));
    }

    /// The rate is the last window's, so an early dense stretch that sped up later
    /// isn't held against the replay, and sunk time is never added to remaining.
    #[test]
    fn the_rate_is_the_last_windows_and_sunk_time_does_not_count() {
        let start = Instant::now();
        let mut pace = ReplayPace::start(plan(400), SINCE, start);
        let _ = pace.check(start + secs(15), at(1.0));
        // 300 s in, 50% done, the last 15 s covering 5%: 150 s to go, a keep
        // even though 300 s + 150 s is past the walk.
        let _ = pace.check(start + secs(285), at(45.0));
        let check = pace.check(start + secs(300), at(50.0)).expect("due");
        assert_close(check.remaining, 150);
        assert_eq!(check.verdict, PaceVerdict::KeepGoing);
    }

    #[test]
    fn the_switch_line_is_one_and_a_quarter_walks() {
        let start = Instant::now();
        let mut pace = ReplayPace::start(plan(100), SINCE, start);
        // 12% per 15 s from 0: 110 s to go, under 125 s.
        let under = pace.check(start + secs(15), at(12.0)).expect("due");
        assert_eq!(under.strikes, 0);
        // 9% per 15 s from 12%: ~132 s to go, over 125 s.
        let over = pace.check(start + secs(30), at(21.0)).expect("due");
        assert_eq!(over.strikes, 1);
    }

    #[test]
    fn a_window_with_no_progress_counts_as_losing() {
        let start = Instant::now();
        let mut pace = ReplayPace::start(plan(400), SINCE, start);
        let check = pace.check(start + secs(15), SINCE).expect("due");
        assert_eq!(check.remaining, None);
        assert_eq!(check.strikes, 1);
    }

    #[test]
    fn a_replay_past_its_target_has_nothing_left() {
        let start = Instant::now();
        let mut pace = ReplayPace::start(plan(1), SINCE, start);
        let check = pace.check(start + secs(15), SINCE + SPAN + 5).expect("due");
        assert_eq!(check.fraction, 1.0);
        assert_eq!(check.remaining, Some(Duration::ZERO));
        assert_eq!(check.verdict, PaceVerdict::KeepGoing);
    }
}
