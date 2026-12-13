//! The transfer dialog's conflict checks in flight, by the dialog's own id, so
//! a check the dialog no longer wants stops: the dialog closed, or its target
//! changed and a new check replaced it.
//!
//! Without this a closed dialog's check over 200,000 sources kept stating them
//! for 10.9 s beside the next dialog's check (2026-12-12, #1950). The dialog
//! only ignored the stale answer; the backend had no way to hear it.
//!
//! The dialog mints the id before it asks, so a cancel can reach here before
//! the check's IPC does (the call carries every source path). That cancel
//! leaves a cancelled token behind, and the late check picks it up and stops at
//! once. A leftover (a cancel that crossed its check's answer) ages out.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use tokio_util::sync::CancellationToken;

use crate::rt::Instant;
use cmdr_fs::ignore_poison::IgnorePoison;

/// How long a cancel nobody picked up waits for its check before it's dropped.
/// Far past any IPC delivery; it only bounds the map.
const UNCLAIMED_CANCEL_TTL: Duration = Duration::from_secs(300);

/// One id's token, and when a cancel left it with nobody registered.
struct Slot {
    token: CancellationToken,
    /// `Some` while no check holds the slot (a cancel that beat its check).
    unclaimed_since: Option<Instant>,
}

/// Every conflict check in flight on one engine, by the dialog's id.
// DEFAULT-OK: no check in flight is the truthful start.
#[derive(Default)]
pub(crate) struct ConflictChecks {
    slots: Mutex<HashMap<String, Slot>>,
}

impl ConflictChecks {
    /// Registers a check under `check_id`. The token comes back already
    /// cancelled when the dialog's cancel beat the check here.
    pub(crate) fn register(self: &Arc<Self>, check_id: String) -> ConflictCheckRegistration {
        let mut slots = self.slots.lock_ignore_poison();
        prune_unclaimed(&mut slots);
        let slot = slots.entry(check_id.clone()).or_insert_with(|| Slot {
            token: CancellationToken::new(),
            unclaimed_since: None,
        });
        slot.unclaimed_since = None;
        let token = slot.token.clone();
        drop(slots);
        ConflictCheckRegistration {
            checks: Arc::clone(self),
            check_id,
            token,
        }
    }

    /// Stops the check under `check_id`, or the one still on its way.
    pub(crate) fn cancel(&self, check_id: &str) {
        let mut slots = self.slots.lock_ignore_poison();
        prune_unclaimed(&mut slots);
        slots
            .entry(check_id.to_string())
            .or_insert_with(|| Slot {
                token: CancellationToken::new(),
                unclaimed_since: Some(crate::rt::now()),
            })
            .token
            .cancel();
    }

    #[cfg(test)]
    pub(crate) fn len(&self) -> usize {
        self.slots.lock_ignore_poison().len()
    }
}

fn prune_unclaimed(slots: &mut HashMap<String, Slot>) {
    let now = crate::rt::now();
    slots.retain(|_, slot| {
        slot.unclaimed_since
            .is_none_or(|since| now.duration_since(since) <= UNCLAIMED_CANCEL_TTL)
    });
}

/// A conflict check's hold on its id. Dropping it (the check answered, or gave
/// up) frees the id.
pub(crate) struct ConflictCheckRegistration {
    checks: Arc<ConflictChecks>,
    check_id: String,
    token: CancellationToken,
}

impl ConflictCheckRegistration {
    /// The token the check stops on.
    pub(crate) fn token(&self) -> CancellationToken {
        self.token.clone()
    }
}

impl Drop for ConflictCheckRegistration {
    fn drop(&mut self) {
        self.checks.slots.lock_ignore_poison().remove(&self.check_id);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_cancel_stops_the_registered_check() {
        let checks = Arc::new(ConflictChecks::default());
        let registration = checks.register("c".into());
        assert!(!registration.token().is_cancelled());
        checks.cancel("c");
        assert!(registration.token().is_cancelled());
    }

    #[test]
    fn a_cancel_that_beats_its_check_hands_it_a_cancelled_token() {
        let checks = Arc::new(ConflictChecks::default());
        checks.cancel("c");
        let registration = checks.register("c".into());
        assert!(registration.token().is_cancelled());
    }

    #[test]
    fn a_finished_check_frees_its_id() {
        let checks = Arc::new(ConflictChecks::default());
        drop(checks.register("c".into()));
        assert_eq!(checks.len(), 0);
        assert!(!checks.register("d".into()).token().is_cancelled());
    }
}
