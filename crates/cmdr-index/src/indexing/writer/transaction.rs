//! The writer-side watch over explicit transactions, which says so if one stays open. The guard that
//! opens one and can't leave it open is [`WriterTransaction`](super::WriterTransaction) (`handle.rs`).

use std::time::{Duration, Instant};

use cmdr_fs::volume::VolumeId;

/// How long an explicit transaction may stay open before the writer says so. A
/// network walk commits every 2 s and a healthy replay finishes in seconds to a
/// minute or two, so five minutes is past anything legitimate.
pub(super) const LONG_TRANSACTION_WARN_AFTER: Duration = Duration::from_secs(5 * 60);

/// How often a transaction that's still open repeats the warning.
pub(super) const LONG_TRANSACTION_WARN_EVERY: Duration = Duration::from_secs(15 * 60);

/// The writer's own watch over explicit transactions. The guard makes a leak
/// unrepresentable for a sender; this catches whatever the guard can't, like a
/// bulk run that hangs while holding one. Read off the connection, so it can't
/// disagree with what SQLite actually has open.
pub(super) struct LongTransactionWatch {
    /// When the current explicit transaction was first seen open, and when the
    /// watch last warned about it.
    open: Option<OpenTransaction>,
}

struct OpenTransaction {
    since: Instant,
    last_warned: Option<Instant>,
    /// Messages the writer handled inside it, for the warning.
    messages: u64,
}

impl LongTransactionWatch {
    pub(super) fn new() -> Self {
        Self { open: None }
    }

    /// Note the writer's state after a message (or an idle wakeup). `explicit_open`
    /// is whether an explicit transaction is open on the connection right now;
    /// `handled_one` whether this call follows a message.
    pub(super) fn observe(&mut self, volume_id: &VolumeId, explicit_open: bool, handled_one: bool) {
        self.observe_at(volume_id, explicit_open, handled_one, Instant::now());
    }

    fn observe_at(&mut self, volume_id: &VolumeId, explicit_open: bool, handled_one: bool, now: Instant) -> bool {
        if !explicit_open {
            self.open = None;
            return false;
        }
        let open = self.open.get_or_insert(OpenTransaction {
            since: now,
            last_warned: None,
            messages: 0,
        });
        if handled_one {
            open.messages += 1;
        }
        let age = now.saturating_duration_since(open.since);
        let due = match open.last_warned {
            None => age >= LONG_TRANSACTION_WARN_AFTER,
            Some(at) => now.saturating_duration_since(at) >= LONG_TRANSACTION_WARN_EVERY,
        };
        if due {
            open.last_warned = Some(now);
            log::warn!(
                "Writer: an explicit transaction on '{volume_id}' has been open for {} min and holds {} \
                 messages; none of them are visible to readers until it commits",
                age.as_secs() / 60,
                open.messages,
            );
        }
        due
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use cmdr_fs::testing::test_volume_id;

    #[test]
    fn a_short_transaction_never_warns() {
        let volume_id = test_volume_id("root");
        let mut watch = LongTransactionWatch::new();
        let start = Instant::now();
        assert!(!watch.observe_at(&volume_id, true, true, start));
        assert!(!watch.observe_at(&volume_id, true, true, start + Duration::from_secs(60)));
        assert!(!watch.observe_at(&volume_id, false, true, start + Duration::from_secs(61)));
    }

    #[test]
    fn a_transaction_left_open_warns_once_then_at_the_repeat_interval() {
        let volume_id = test_volume_id("root");
        let mut watch = LongTransactionWatch::new();
        let start = Instant::now();
        watch.observe_at(&volume_id, true, true, start);
        assert!(watch.observe_at(&volume_id, true, true, start + LONG_TRANSACTION_WARN_AFTER));
        assert!(
            !watch.observe_at(
                &volume_id,
                true,
                true,
                start + LONG_TRANSACTION_WARN_AFTER + Duration::from_secs(60)
            ),
            "a warning per message would flood the log"
        );
        assert!(watch.observe_at(
            &volume_id,
            true,
            true,
            start + LONG_TRANSACTION_WARN_AFTER + LONG_TRANSACTION_WARN_EVERY
        ));
    }

    #[test]
    fn a_commit_starts_the_clock_over() {
        let volume_id = test_volume_id("root");
        let mut watch = LongTransactionWatch::new();
        let start = Instant::now();
        watch.observe_at(&volume_id, true, true, start);
        watch.observe_at(&volume_id, false, false, start + Duration::from_secs(240));
        assert!(
            !watch.observe_at(&volume_id, true, true, start + LONG_TRANSACTION_WARN_AFTER),
            "a fresh transaction is only seconds old"
        );
    }
}
