//! When the wake loop may next speak, and how long it parks in between.
//!
//! Pure: values in, values out, no clock and no state. `writer.rs` owns the `not_before` stamp
//! these functions compute and the timer they size; everything about WHEN is decided here so it
//! can be tested without an app handle or a thread.

use std::time::Duration;

use super::channel::{WakeCompletion, WakeControl};

/// How long the loop waits with nothing scheduled. It would be correct to wait forever (every
/// arrival is a message), but a bounded park means a clock jump or a missed re-arm costs one
/// minute of latency rather than a loop that never wakes again.
pub(super) const IDLE_POLL: Duration = Duration::from_secs(60);

/// ⚠️ **How long a declined attempt waits before trying again, and why the loop needs one at
/// all.** A deadline that has passed stays passed. Without a backoff the park would compute to
/// zero, `recv_timeout` would return instantly, and the loop would spin a core flat for as long
/// as an overdue row sits there — the ordinary state for anybody without consent or an API key.
/// A gate or settings change clears it, so opening the gate is felt at once.
pub(super) const DECLINED_WAKE_BACKOFF: Duration = Duration::from_secs(5 * 60);

/// Whether the loop may attempt a wake at all right now.
///
/// A force is a developer explicitly asking for one, so it skips both clocks: the inbox's
/// deadlines and the `not_before` stamp that carries every backoff and the spacing.
pub(super) fn may_attempt(forced: bool, inbox_due: bool, not_before: u64, now: u64) -> bool {
    forced || (now >= not_before && inbox_due)
}

/// ⚠️ **The least time between two wakes, and the reason it is not the cadence slider.**
///
/// The slider (`WAKE_DELAY_STOPS`, five seconds at its attentive end) says how QUICKLY the agent
/// reacts to something interesting. This says how OFTEN it may speak at all. Conflating the two
/// is what let a five-second setting mean 43 model calls in seven minutes on 2026-09-03, which
/// burned 374,127 tokens and exhausted the user's provider quota.
///
/// Fifteen minutes: an uninvited colleague interrupting four times an hour is already at the edge
/// of welcome, and it caps a miscalibration at 96 wakes a day rather than the roughly 8,800 that
/// day's rate extrapolates to. A force skips it, and so does the follow-up a rejected sweep
/// earns: that one answers something the user just did.
pub(super) const MIN_WAKE_SPACING: Duration = Duration::from_secs(15 * 60);

/// How long the loop stays quiet the first time the provider refused in a way it will refuse
/// again; each refusal in a row doubles it, up to [`PROVIDER_REFUSAL_BACKOFF_MAX`].
///
/// A rejected key, an exhausted quota, or a model the provider doesn't serve are settled facts
/// about the rest of the day, not transient failures worth retrying at the ordinary pace. After
/// the 2026-09-03 quota died at 09:06 local, the app sent 261 further requests over roughly six
/// hours and every one came back 403. Six hours turns that into four attempts, and a settings,
/// readiness, or provider change (which is what fixing the key sends) lifts it at once rather
/// than making the user wait it out.
pub(super) const PROVIDER_REFUSAL_BACKOFF: Duration = Duration::from_secs(6 * 60 * 60);

/// The longest the refusal tier holds the loop, however many refusals in a row.
///
/// A day: two installs kept a refusing provider for ten days (#1090), and a flat six hours would
/// still ask it 40 times over that stretch. A day apart keeps one attempt a day, so a quota that
/// refills on its own (nothing the app hears about) is noticed by the next day at the latest.
pub(super) const PROVIDER_REFUSAL_BACKOFF_MAX: Duration = Duration::from_secs(24 * 60 * 60);

/// How long the loop stays quiet the first time a wake finds the provider overloaded through all
/// of its turn's retries; each busy wake in a row doubles it, up to [`PROVIDER_BUSY_BACKOFF_MAX`].
///
/// The middle tier between the two above, decided 2026-11-04 (#921): an overload is transient and
/// the key is fine, so six hours would punish the user for Google's busy night, but the ordinary
/// fifteen-minute spacing walks a wake straight back into the same overload.
pub(super) const PROVIDER_BUSY_BACKOFF: Duration = Duration::from_secs(30 * 60);

/// The longest the busy tier holds the loop, however many busy wakes in a row.
pub(super) const PROVIDER_BUSY_BACKOFF_MAX: Duration = Duration::from_secs(2 * 60 * 60);

/// The longest a run of transient failures holds the loop. The first waits only
/// [`MIN_WAKE_SPACING`] (one flaky request is not worth more), and each one in a row doubles it.
///
/// Four hours: a provider that times out or answers 5xx on every wake for days was #1090's other
/// possible shape, 96 requests a day. Gentler than the refusal tier's day, because a network or
/// an outage comes back on its own and nothing the app hears says when.
pub(super) const TRANSIENT_FAILURE_BACKOFF_MAX: Duration = Duration::from_secs(4 * 60 * 60);

/// The loop's whole "may it speak yet" state: the `not_before` stamp, and the three streaks its
/// doubling backoffs grow by. `writer.rs` holds it; only [`pacing_after`] moves it.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(super) struct Pacing {
    /// Unix seconds before which no wake is attempted.
    pub(super) not_before: u64,
    /// Busy wakes in a row, reset by any wake that got past the overload and by a settings,
    /// readiness, or provider change (which can mean another provider).
    pub(super) busy_streak: u32,
    /// Refused wakes in a row, reset by the first answer and by a settings, readiness, or
    /// provider change. ❌ Not by a transient failure: that proves nothing about the key.
    pub(super) refused_streak: u32,
    /// Transient failures in a row (timeouts, 5xx, dropped streams, our own store), reset by
    /// anything the provider answered (an answer, a refusal, a busy reply) and by a settings,
    /// readiness, or provider change.
    pub(super) failed_streak: u32,
}

/// How many settled refusals in a row it takes before the status corner tells the person.
///
/// Two: one refusal can be a quota that refills by itself, but a second in a row (six hours
/// after the first) is most likely a key or a model only the person can fix, and the next try
/// is 12 hours further out. Below it the backoff stays silent, as the rest of the loop does.
/// The streak is stored (`persist::save_refusals`), so a restart doesn't start the count over.
/// ❌ Never counts a transient failure or a busy reply: those pass on their own.
pub(super) const REFUSALS_BEFORE_NOTICE: u32 = 2;

impl Pacing {
    /// Whether the refusal streak is long enough that the corner should say so
    /// ([`REFUSALS_BEFORE_NOTICE`]). Moves exactly with `refused_streak`, so whatever ends the
    /// streak (an answer, a settings, readiness, or provider change) takes the notice down.
    pub(super) fn tells_the_person(&self) -> bool {
        self.refused_streak >= REFUSALS_BEFORE_NOTICE
    }
}

/// What a control message does to the `not_before` stamp.
enum ControlWait {
    /// Drop the stamp: whatever the loop last decided may no longer hold, so act now.
    Clear,
    /// Leave the stamp alone. The message says nothing about whether the loop may speak.
    Keep,
    /// Stamp this far ahead, from now.
    For(Duration),
}

/// The pacing a control message leaves behind, given the one the loop holds now.
///
/// The whole of the loop's "may it speak yet" policy, in one pure place: a gate moving clears
/// the wait, a wake that spoke imposes the spacing, a run of transient failures a doubling
/// spacing, a busy provider a doubling wait, and a provider that refused a long doubling one.
pub(super) fn pacing_after(control: &WakeControl, pacing: Pacing, now: u64) -> Pacing {
    let not_before = match wait_after(control, pacing) {
        ControlWait::Clear => 0,
        ControlWait::Keep => pacing.not_before,
        ControlWait::For(wait) => now.saturating_add(wait.as_secs()),
    };
    let streaks = match control {
        // The provider answered busy, so it was reachable: a run of transient failures ends.
        WakeControl::WakeFinished(WakeCompletion::ProviderBusy) => Pacing {
            busy_streak: pacing.busy_streak.saturating_add(1),
            failed_streak: 0,
            ..pacing
        },
        // A refusal got past any overload and any outage, so those streaks end.
        WakeControl::WakeFinished(WakeCompletion::ProviderRefused) => Pacing {
            busy_streak: 0,
            refused_streak: pacing.refused_streak.saturating_add(1),
            failed_streak: 0,
            ..pacing
        },
        // A transient failure proves nothing about the key or the load, only that this try
        // didn't get through.
        WakeControl::WakeFinished(WakeCompletion::Unanswered) => Pacing {
            failed_streak: pacing.failed_streak.saturating_add(1),
            ..pacing
        },
        WakeControl::WakeFinished(WakeCompletion::Wake)
        | WakeControl::SettingsChanged
        | WakeControl::ReadinessChanged
        | WakeControl::ProviderChanged => Pacing::default(),
        // The settings the app quit with, configured again: the refusals they earned still stand.
        WakeControl::ProviderConfigured => Pacing {
            refused_streak: pacing.refused_streak,
            ..Pacing::default()
        },
        // A cancel, a force, or a rejection is the user, not the provider. A follow-up that
        // wasn't busy or refused says nothing about the next wake's provider (it may have ended
        // on anything).
        WakeControl::WakeFinished(WakeCompletion::Cancelled | WakeCompletion::FollowUp)
        | WakeControl::ForceWake(_)
        | WakeControl::SweepRejected { .. }
        | WakeControl::WakeUnreported => pacing,
    };
    Pacing { not_before, ..streaks }
}

/// [`pacing_after`] while the app is still launching: until the launch's first AI configuration
/// lands ([`WakeControl::ProviderConfigured`]), a readiness move is the app coming up (its first
/// reading, then the provider becoming known), not the person changing anything, so it keeps the
/// refusal streak the store read back. Every other message counts as it always does.
///
/// ⚠️ Without this, every launch would clear a stored streak, and someone who quits Cmdr daily
/// would never see the notice the streak raises.
pub(super) fn pacing_while_launching(control: &WakeControl, pacing: Pacing, now: u64) -> Pacing {
    let paced = pacing_after(control, pacing, now);
    match control {
        WakeControl::ReadinessChanged => Pacing {
            refused_streak: pacing.refused_streak,
            ..paced
        },
        _ => paced,
    }
}

/// `base` after `streak` of its kind in a row before this one, doubled each time, never past `max`.
fn doubling(base: Duration, max: Duration, streak: u32) -> Duration {
    base.saturating_mul(1 << streak.min(8)).min(max)
}

fn wait_after(control: &WakeControl, pacing: Pacing) -> ControlWait {
    match control {
        WakeControl::WakeFinished(WakeCompletion::Wake | WakeCompletion::Cancelled) => {
            ControlWait::For(MIN_WAKE_SPACING)
        }
        WakeControl::WakeFinished(WakeCompletion::Unanswered) => ControlWait::For(doubling(
            MIN_WAKE_SPACING,
            TRANSIENT_FAILURE_BACKOFF_MAX,
            pacing.failed_streak,
        )),
        WakeControl::WakeFinished(WakeCompletion::ProviderRefused) => ControlWait::For(doubling(
            PROVIDER_REFUSAL_BACKOFF,
            PROVIDER_REFUSAL_BACKOFF_MAX,
            pacing.refused_streak,
        )),
        WakeControl::WakeFinished(WakeCompletion::ProviderBusy) => ControlWait::For(doubling(
            PROVIDER_BUSY_BACKOFF,
            PROVIDER_BUSY_BACKOFF_MAX,
            pacing.busy_streak,
        )),
        // A follow-up answers something the user just did, so it neither earns a spacing nor
        // lifts the one a wake left: clearing here would let a rejection the user clicked
        // through pull an unrelated wake in ahead of its turn.
        WakeControl::WakeFinished(WakeCompletion::FollowUp) => ControlWait::Keep,
        // The rows coming back say nothing about pacing; the `WakeFinished` right behind it does.
        WakeControl::WakeUnreported => ControlWait::Keep,
        // ❌ Never `WakeFinished(_)` with a wildcard: a completion added later would silently
        // inherit the ordinary spacing, which is the whole thing this file exists to prevent.
        WakeControl::SettingsChanged
        | WakeControl::ReadinessChanged
        | WakeControl::ProviderChanged
        | WakeControl::ProviderConfigured
        | WakeControl::ForceWake(_)
        | WakeControl::SweepRejected { .. } => ControlWait::Clear,
    }
}

/// Fold a waiting follow-up's coalescing window into the park the inbox asked for.
///
/// ⚠️ **An OVERDUE follow-up must not shorten the park**, which is the same spin trap
/// [`park_for`] guards for the inbox and it bites for a different reason. A window that has
/// closed and is still waiting means this pass declined to act on it, and the only reason it
/// can is that a background turn is already running. That turn takes minutes, and a
/// zero-length `recv_timeout` for its whole duration would spin a core flat. The
/// `WakeFinished` control message wakes the loop the moment it can be acted on.
pub(super) fn park_with_follow_up(wake: Duration, next_follow_up: Option<u64>, now: u64) -> Duration {
    match next_follow_up {
        Some(due) if due > now => wake.min(Duration::from_secs(due - now)),
        _ => wake,
    }
}

/// How long to park, given what is waiting and when a wake may next be attempted.
///
/// ⚠️ Capped at [`IDLE_POLL`] and floored by `not_before`. The floor is the load-bearing half: a
/// deadline in the past yields a zero-length park, and a zero-length `recv_timeout` returns
/// instantly, so without it an overdue row the loop declines to act on spins a core flat.
pub(super) fn park_for(next_deadline: Option<u64>, not_before: u64, now: u64) -> Duration {
    let Some(due) = next_deadline else {
        return IDLE_POLL;
    };
    Duration::from_secs(due.max(not_before).saturating_sub(now)).min(IDLE_POLL)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::agent::wake::channel::WakeCompletion;

    /// The policy the tests pin, in seconds: a wake may speak once a quarter of an hour.
    const SPACING_SECS: u64 = 15 * 60;
    /// And a provider that refused is left alone for six hours, doubling to a day.
    const REFUSAL_SECS: u64 = 6 * 60 * 60;
    const REFUSAL_MAX_SECS: u64 = 24 * 60 * 60;
    /// A run of transient failures: the spacing, doubling to four hours.
    const TRANSIENT_MAX_SECS: u64 = 4 * 60 * 60;
    /// A busy provider: half an hour, doubling to two hours.
    const BUSY_SECS: u64 = 30 * 60;
    const BUSY_MAX_SECS: u64 = 2 * 60 * 60;

    /// The stamp a control leaves, from a stamp with no busy streak behind it.
    fn stamp_of(control: &WakeControl, not_before: u64, now: u64) -> u64 {
        pacing_after(
            control,
            Pacing {
                not_before,
                ..Pacing::default()
            },
            now,
        )
        .not_before
    }

    /// ⚠️ **The busy tier sits between the two others.** An overloaded provider is transient
    /// (the key is fine), so six hours would punish the user for a busy night, and the ordinary
    /// spacing walks back into the overload. Half an hour, doubling while it stays busy, never
    /// past two hours.
    #[test]
    fn a_busy_provider_backs_off_half_an_hour_doubling_to_two_hours() {
        let now = 1_780_000_000;
        let busy = WakeControl::WakeFinished(WakeCompletion::ProviderBusy);
        let mut pacing = Pacing::default();
        let mut waits = Vec::new();
        for _ in 0..5 {
            pacing = pacing_after(&busy, pacing, now);
            waits.push(pacing.not_before - now);
        }

        assert_eq!(
            waits,
            vec![BUSY_SECS, 2 * BUSY_SECS, BUSY_MAX_SECS, BUSY_MAX_SECS, BUSY_MAX_SECS]
        );
        const { assert!(BUSY_SECS > SPACING_SECS && BUSY_MAX_SECS < REFUSAL_SECS) };
    }

    /// A wake that got through ends the streak, so the next overload starts again at half an
    /// hour; so does a settings or readiness change, which can mean another provider. A force or
    /// a follow-up that wasn't busy leaves it where it was.
    #[test]
    fn the_busy_streak_resets_once_the_provider_answers_or_the_slot_changes() {
        let now = 1_780_000_000;
        let busy = WakeControl::WakeFinished(WakeCompletion::ProviderBusy);
        let streaked = pacing_after(&busy, pacing_after(&busy, Pacing::default(), now), now);
        assert_eq!(streaked.busy_streak, 2);

        for control in [
            WakeControl::WakeFinished(WakeCompletion::Wake),
            WakeControl::WakeFinished(WakeCompletion::ProviderRefused),
            WakeControl::SettingsChanged,
            WakeControl::ReadinessChanged,
            WakeControl::ProviderChanged,
        ] {
            let after = pacing_after(&control, streaked, now);
            assert_eq!(after.busy_streak, 0, "{control:?} ends the streak");
            assert_eq!(
                pacing_after(&busy, after, now).not_before - now,
                BUSY_SECS,
                "after {control:?} the next busy wake waits half an hour again"
            );
        }
        assert_eq!(
            pacing_after(&WakeControl::WakeFinished(WakeCompletion::FollowUp), streaked, now).busy_streak,
            2
        );
    }

    /// Fixing things is felt at once here too: a settings or readiness change lifts a busy wait.
    #[test]
    fn a_settings_or_readiness_change_lifts_a_busy_backoff() {
        let now = 1_780_000_000;
        let held = stamp_of(&WakeControl::WakeFinished(WakeCompletion::ProviderBusy), 0, now);
        assert_eq!(held, now + BUSY_SECS);
        for control in [
            WakeControl::ReadinessChanged,
            WakeControl::SettingsChanged,
            WakeControl::ProviderChanged,
        ] {
            assert_eq!(stamp_of(&control, held, now), 0, "{control:?} lifts it");
        }
    }

    /// ⚠️ The spin guard. A deadline that has passed keeps having passed, so a park computed
    /// from it alone is zero-length, and a zero-length `recv_timeout` returns instantly. An
    /// overdue row the loop declines to act on is the ordinary state for anybody without
    /// consent or an API key — this is the difference between a parked thread and a hot core.
    #[test]
    fn an_overdue_row_the_loop_declined_parks_instead_of_spinning() {
        let overdue = Some(1_780_000_000);
        let now = 1_780_000_500;

        assert_eq!(park_for(overdue, 0, now), Duration::ZERO, "the deadline alone says now");
        assert_eq!(
            park_for(overdue, now + 30, now),
            Duration::from_secs(30),
            "the backoff is what keeps the thread asleep"
        );
        assert_eq!(
            park_for(overdue, now + DECLINED_WAKE_BACKOFF.as_secs(), now),
            IDLE_POLL,
            "a longer backoff still re-checks once a minute; `try_wake`'s own guard holds the rest"
        );
    }

    /// A deadline still ahead is honoured to the second, so the agent stays as attentive as the
    /// cadence setting asks.
    #[test]
    fn a_future_deadline_is_parked_for_exactly() {
        assert_eq!(park_for(Some(1_780_000_030), 0, 1_780_000_000), Duration::from_secs(30));
    }

    /// An empty inbox, or one holding only cold rows, waits out the idle poll rather than
    /// forever: a clock jump or a missed re-arm then costs a minute, not the rest of the run.
    #[test]
    fn nothing_waiting_falls_back_to_the_idle_poll() {
        assert_eq!(park_for(None, 0, 1_780_000_000), IDLE_POLL);
        assert_eq!(
            park_for(Some(1_780_009_999), 0, 1_780_000_000),
            IDLE_POLL,
            "and a distant deadline is capped, so the loop re-checks its own arithmetic"
        );
    }

    /// A rejection's coalescing window is the second clock the loop parks against, so a window
    /// closing soon has to shorten the wait: otherwise the ask sits until something unrelated
    /// wakes the loop.
    #[test]
    fn a_coalescing_window_closing_soon_shortens_the_park() {
        let now = 1_780_000_000;

        assert_eq!(
            park_with_follow_up(IDLE_POLL, Some(now + 5), now),
            Duration::from_secs(5)
        );
        assert_eq!(
            park_with_follow_up(Duration::from_secs(2), Some(now + 5), now),
            Duration::from_secs(2),
            "and the shorter of the two clocks wins"
        );
    }

    /// ⚠️ The follow-up half of the spin guard. A window that closed and is STILL waiting means
    /// a background turn is running, and that turn takes minutes: a zero-length park for its
    /// whole duration would spin a core flat. `WakeFinished` is what wakes the loop instead.
    #[test]
    fn an_overdue_follow_up_the_loop_declined_parks_instead_of_spinning() {
        let now = 1_780_000_000;

        assert_eq!(park_with_follow_up(IDLE_POLL, Some(now - 300), now), IDLE_POLL);
        assert_eq!(park_with_follow_up(IDLE_POLL, Some(now), now), IDLE_POLL);
        assert_eq!(park_with_follow_up(IDLE_POLL, None, now), IDLE_POLL);
    }

    /// ⚠️ **The seatbelt.** Two wakes cannot run closer together than [`MIN_WAKE_SPACING`],
    /// however overdue the inbox is and however short the cadence slider is set. A wake that
    /// RAN used to clear the stamp outright, so the next deadline brought the agent straight
    /// back: with the five-second hot cadence that meant back-to-back model calls, which is how
    /// 43 of them happened in seven minutes on 2026-09-03.
    #[test]
    fn two_wakes_cannot_run_closer_together_than_the_spacing() {
        let now = 1_780_000_000;

        let stamp = stamp_of(&WakeControl::WakeFinished(WakeCompletion::Wake), 0, now);

        assert_eq!(stamp, now + SPACING_SECS);
        assert!(
            !may_attempt(false, true, stamp, now + SPACING_SECS - 1),
            "an inbox due a second early still waits"
        );
        assert!(
            may_attempt(false, true, stamp, now + SPACING_SECS),
            "and the spacing expires to the second"
        );
    }

    /// A settings or readiness change is a reason the last decision no longer holds, so it is
    /// felt at once: somebody who just turned the agent on, granted disk access, or set a key
    /// must not wait out a spacing earned before any of that.
    #[test]
    fn a_settings_or_readiness_change_clears_the_wait_immediately() {
        let now = 1_780_000_000;
        let held = now + SPACING_SECS;

        for control in [WakeControl::SettingsChanged, WakeControl::ReadinessChanged] {
            assert_eq!(stamp_of(&control, held, now), 0, "{control:?} has to be felt now");
        }
        assert!(may_attempt(false, true, 0, now));
    }

    /// ⚠️ **A follow-up neither imposes a spacing nor lifts one.** It answers something the user
    /// just did, so it is not the agent speaking uninvited; but clearing the stamp would let a
    /// rejection the user clicked through pull an unrelated wake in ahead of its spacing.
    #[test]
    fn a_follow_up_leaves_the_wakes_spacing_exactly_as_it_found_it() {
        let now = 1_780_000_000;
        let held = now + 600;

        let stamp = stamp_of(&WakeControl::WakeFinished(WakeCompletion::FollowUp), held, now);

        assert_eq!(stamp, held);
        assert_eq!(
            stamp_of(&WakeControl::WakeFinished(WakeCompletion::FollowUp), 0, now),
            0,
            "and it invents no wait where there was none"
        );
    }

    /// ⚠️ **A dead key costs a handful of attempts a day, not hundreds.** After the 2026-09-03
    /// quota died at 09:06 local, the app kept firing: 261 further requests over roughly six
    /// hours, every one rejected. Six hours of quiet turns that into four.
    #[test]
    fn a_provider_that_refused_holds_the_agent_off_for_hours() {
        let now = 1_780_000_000;

        let stamp = stamp_of(&WakeControl::WakeFinished(WakeCompletion::ProviderRefused), 0, now);

        assert_eq!(stamp, now + REFUSAL_SECS);
        assert!(
            !may_attempt(false, true, stamp, now + REFUSAL_SECS - 1),
            "and the inbox filling all day does not shorten it"
        );
    }

    /// ⚠️ **Fixing the key is felt at once.** Swapping a bad key for a good one leaves readiness
    /// `Ready` both times, so `ProviderChanged` (what `configure_ai` sends on every AI settings
    /// push) is what carries the fix; waiting out hours after the user has already fixed the
    /// thing would read as the agent having given up on them.
    #[test]
    fn a_settings_readiness_or_provider_change_lifts_a_dead_keys_backoff() {
        let now = 1_780_000_000;
        let held = stamp_of(&WakeControl::WakeFinished(WakeCompletion::ProviderRefused), 0, now);

        for control in [
            WakeControl::ReadinessChanged,
            WakeControl::SettingsChanged,
            WakeControl::ProviderChanged,
        ] {
            assert_eq!(stamp_of(&control, held, now), 0, "{control:?} lifts it");
        }
    }

    /// ⚠️ **A provider that keeps refusing is asked less and less often** (#1090). Two installs
    /// retried a provider that failed identically on every first call, 96 times a day for ten
    /// days. A settled refusal now waits six hours, then 12, then a day at most: a dead key left
    /// alone for a week costs about ten requests rather than 900.
    #[test]
    fn repeated_refusals_space_out_to_a_day() {
        let refused = WakeControl::WakeFinished(WakeCompletion::ProviderRefused);
        // A scripted clock: each wake runs the moment the previous backoff ends.
        let mut now = 1_780_000_000;
        let mut pacing = Pacing::default();
        let mut waits = Vec::new();
        for _ in 0..5 {
            assert!(
                may_attempt(false, true, pacing.not_before, now),
                "the backoff has ended"
            );
            pacing = pacing_after(&refused, pacing, now);
            let wait = pacing.not_before - now;
            assert!(
                !may_attempt(false, true, pacing.not_before, now + wait - 1),
                "and holds to the second"
            );
            waits.push(wait);
            now += wait;
        }

        assert_eq!(
            waits,
            vec![
                REFUSAL_SECS,
                2 * REFUSAL_SECS,
                REFUSAL_MAX_SECS,
                REFUSAL_MAX_SECS,
                REFUSAL_MAX_SECS
            ]
        );
    }

    /// The first answer ends the refusal streak, and so does any change to what the wake talks
    /// to: the next refusal starts again at six hours.
    #[test]
    fn an_answer_or_a_provider_change_resets_the_refusal_streak() {
        let now = 1_780_000_000;
        let refused = WakeControl::WakeFinished(WakeCompletion::ProviderRefused);
        let streaked = pacing_after(&refused, pacing_after(&refused, Pacing::default(), now), now);
        assert_eq!(streaked.refused_streak, 2);

        for control in [
            WakeControl::WakeFinished(WakeCompletion::Wake),
            WakeControl::SettingsChanged,
            WakeControl::ReadinessChanged,
            WakeControl::ProviderChanged,
        ] {
            let after = pacing_after(&control, streaked, now);
            assert_eq!(after.refused_streak, 0, "{control:?} ends the streak");
            assert_eq!(
                pacing_after(&refused, after, now).not_before - now,
                REFUSAL_SECS,
                "after {control:?} the next refusal waits six hours again"
            );
        }
    }

    /// ⚠️ **One transient failure keeps today's retry; a run of them backs off gently.** A
    /// timeout, a 5xx, or a dropped stream says nothing about the key, so the first one waits only
    /// the ordinary spacing. But a provider that times out on every wake for days is the same 96
    /// requests a day #1090 counted, so each one in a row doubles the wait, to four hours at most:
    /// gentler than a refusal's day, since the network comes back on its own.
    #[test]
    fn repeated_transient_failures_space_out_to_four_hours() {
        let unanswered = WakeControl::WakeFinished(WakeCompletion::Unanswered);
        let mut now = 1_780_000_000;
        let mut pacing = Pacing::default();
        let mut waits = Vec::new();
        for _ in 0..7 {
            assert!(may_attempt(false, true, pacing.not_before, now));
            pacing = pacing_after(&unanswered, pacing, now);
            let wait = pacing.not_before - now;
            waits.push(wait);
            now += wait;
        }

        assert_eq!(
            waits,
            vec![
                SPACING_SECS,
                2 * SPACING_SECS,
                4 * SPACING_SECS,
                8 * SPACING_SECS,
                TRANSIENT_MAX_SECS,
                TRANSIENT_MAX_SECS,
                TRANSIENT_MAX_SECS
            ]
        );
        const { assert!(TRANSIENT_MAX_SECS < REFUSAL_MAX_SECS) };
    }

    /// Any answer ends a run of transient failures, and so does a settings, readiness, or
    /// provider change; a refusal or a busy answer did reach the provider, so they end it too.
    #[test]
    fn an_answer_or_a_change_resets_the_transient_streak() {
        let now = 1_780_000_000;
        let unanswered = WakeControl::WakeFinished(WakeCompletion::Unanswered);
        let streaked = pacing_after(&unanswered, pacing_after(&unanswered, Pacing::default(), now), now);
        assert_eq!(streaked.failed_streak, 2);

        for control in [
            WakeControl::WakeFinished(WakeCompletion::Wake),
            WakeControl::WakeFinished(WakeCompletion::ProviderRefused),
            WakeControl::WakeFinished(WakeCompletion::ProviderBusy),
            WakeControl::SettingsChanged,
            WakeControl::ReadinessChanged,
            WakeControl::ProviderChanged,
        ] {
            let after = pacing_after(&control, streaked, now);
            assert_eq!(after.failed_streak, 0, "{control:?} ends the streak");
            assert_eq!(
                pacing_after(&unanswered, after, now).not_before - now,
                SPACING_SECS,
                "after {control:?} the next transient failure waits the spacing again"
            );
        }
    }

    /// A transient failure doesn't end a refusal or busy streak: only an ANSWER proves the
    /// provider works, so one flaky request between two refusals can't restart the doubling at
    /// six hours. A cancel is the user, so it moves no streak at all and waits the spacing.
    #[test]
    fn a_transient_failure_or_a_cancel_leaves_the_other_streaks_alone() {
        let now = 1_780_000_000;
        let refused = WakeControl::WakeFinished(WakeCompletion::ProviderRefused);
        let busy = WakeControl::WakeFinished(WakeCompletion::ProviderBusy);
        let streaked = pacing_after(&busy, pacing_after(&refused, Pacing::default(), now), now);

        let after = pacing_after(&WakeControl::WakeFinished(WakeCompletion::Unanswered), streaked, now);
        assert_eq!((after.refused_streak, after.busy_streak), (1, 1));
        assert_eq!(pacing_after(&refused, after, now).not_before - now, 2 * REFUSAL_SECS);

        let cancelled = pacing_after(&WakeControl::WakeFinished(WakeCompletion::Cancelled), after, now);
        assert_eq!(cancelled.not_before - now, SPACING_SECS);
        assert_eq!(
            (cancelled.refused_streak, cancelled.busy_streak, cancelled.failed_streak),
            (after.refused_streak, after.busy_streak, after.failed_streak)
        );
    }

    /// The two clocks a wake waits on, and the one thing that skips them. A force replaces the
    /// timer rather than adding to it, which is the whole point of the developer hook.
    #[test]
    fn a_stamped_wait_holds_a_wake_back_and_a_force_walks_past_it() {
        let now = 1_780_000_000;

        assert!(!may_attempt(false, true, now + 60, now), "the stamp holds it");
        assert!(
            !may_attempt(false, false, 0, now),
            "and so does an inbox with nothing due"
        );
        assert!(may_attempt(false, true, now, now), "the stamp expires to the second");
        assert!(may_attempt(true, false, now + 9_999, now), "a force skips both clocks");
    }

    /// ⚠️ **The corner speaks up only once refusals are a pattern** (`REFUSALS_BEFORE_NOTICE`).
    /// One refused wake can be a quota that refills by itself; two in a row is a key or a
    /// model the person has to fix. Transient failures and busy replies never count toward it,
    /// and an answer or any change to the provider takes it down again.
    #[test]
    fn only_a_run_of_settled_refusals_tells_the_person() {
        let now = 1_780_000_000;
        let refused = WakeControl::WakeFinished(WakeCompletion::ProviderRefused);
        let mut pacing = Pacing::default();
        for _ in 1..REFUSALS_BEFORE_NOTICE {
            pacing = pacing_after(&refused, pacing, now);
            assert!(
                !pacing.tells_the_person(),
                "{} refusal(s) stay quiet",
                pacing.refused_streak
            );
        }
        pacing = pacing_after(&refused, pacing, now);
        assert!(pacing.tells_the_person());

        // A timeout or a busy reply after that neither raises nor clears it: neither says
        // anything new about the key.
        let after_timeout = pacing_after(&WakeControl::WakeFinished(WakeCompletion::Unanswered), pacing, now);
        assert!(after_timeout.tells_the_person());

        for control in [
            WakeControl::WakeFinished(WakeCompletion::Wake),
            WakeControl::SettingsChanged,
            WakeControl::ReadinessChanged,
            WakeControl::ProviderChanged,
        ] {
            assert!(
                !pacing_after(&control, pacing, now).tells_the_person(),
                "{control:?} takes the notice down"
            );
        }

        let mut flaky = Pacing::default();
        for _ in 0..10 {
            flaky = pacing_after(&WakeControl::WakeFinished(WakeCompletion::Unanswered), flaky, now);
            flaky = pacing_after(&WakeControl::WakeFinished(WakeCompletion::ProviderBusy), flaky, now);
        }
        assert!(!flaky.tells_the_person(), "transient and busy failures never raise it");
    }

    /// The second refusal in a row raises the notice, about six hours after the first: one can
    /// be a quota that refills, two is a key or a model.
    #[test]
    fn the_second_refusal_in_a_row_tells_the_person() {
        let now = 1_780_000_000;
        let refused = WakeControl::WakeFinished(WakeCompletion::ProviderRefused);
        let once = pacing_after(&refused, Pacing::default(), now);
        assert!(!once.tells_the_person(), "one refusal stays quiet");
        assert_eq!(
            once.not_before,
            now + REFUSAL_SECS,
            "and the second comes six hours later"
        );
        assert!(pacing_after(&refused, once, once.not_before).tells_the_person());
    }

    /// ⚠️ **A launch is not the person changing anything.** The app's first readiness reading and
    /// its first AI configuration both arrive as control messages at every launch, and letting
    /// them reset the stored refusal streak would hide the notice from anyone who quits Cmdr
    /// daily. Everything else still resets it, launch or not.
    #[test]
    fn a_launch_keeps_the_stored_refusal_streak_and_a_real_change_still_clears_it() {
        let now = 1_780_000_000;
        let restored = Pacing {
            refused_streak: REFUSALS_BEFORE_NOTICE,
            ..Pacing::default()
        };
        for control in [WakeControl::ReadinessChanged, WakeControl::ProviderConfigured] {
            let after = pacing_while_launching(&control, restored, now);
            assert!(after.tells_the_person(), "{control:?} at launch keeps the notice");
            assert_eq!(after.not_before, 0, "{control:?} still lifts the wait");
        }
        for control in [
            WakeControl::WakeFinished(WakeCompletion::Wake),
            WakeControl::SettingsChanged,
            WakeControl::ProviderChanged,
        ] {
            assert!(
                !pacing_while_launching(&control, restored, now).tells_the_person(),
                "{control:?} clears the notice even at launch"
            );
        }
        // Once the launch has settled, readiness moving is a change like any other.
        assert!(!pacing_after(&WakeControl::ReadinessChanged, restored, now).tells_the_person());
    }
}
