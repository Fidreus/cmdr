//! An item on its way to a ` (recovered)` name. The person hears of that name only once the item has
//! it (from the sweep's notice, or the operation's last event), so the ledger says it first:
//! [`Keeping::at`] writes the name down before the item moves there, and the record goes once the
//! person was told ([`retire_once_told`]). A launch that finds such a record with its item moved
//! tells them (`in_flight_sweep_kept.rs`).

use cmdr_fs::app_path::AppPathBuf;
use cmdr_fs::ignore_poison::IgnorePoison;

use super::super::state::WriteOperationState;
use super::records::Listed;
use super::{Ledger, OnDisk, Record, TrackedRecord};

/// The record of one item while names are tried for it, changed in place, so whoever holds it has
/// the one the ledger does at every moment.
pub(crate) struct Keeping<'a> {
    ledger: &'a Ledger,
    record: std::sync::Mutex<&'a mut Record>,
}

impl<'a> Keeping<'a> {
    pub(super) fn new(ledger: &'a Ledger, record: &'a mut Record) -> Self {
        Self {
            ledger,
            record: std::sync::Mutex::new(record),
        }
    }

    /// For the item `state`'s operation holds as `tracked`.
    pub(crate) fn of(state: &'a WriteOperationState, tracked: &'a mut TrackedRecord<AppPathBuf>) -> Self {
        Self::new(Ledger::of(state), &mut tracked.record)
    }

    /// The item is about to be moved to `name`, beside its own: on disk before this resolves, with
    /// nothing left there of the name tried before. A ledger that can't write it changes nothing,
    /// and the move goes ahead all the same.
    pub(crate) async fn at(&self, name: Option<String>) {
        let was = self.record();
        let mut now = was.clone();
        let Record::Tracked(item) = &mut now else {
            return;
        };
        item.kept_name = name;
        if now == was {
            return;
        }
        // The new line first, so no moment has neither.
        if self.ledger.record_and_wait(&now).await == OnDisk::Missing {
            self.ledger.retire_record(&now);
            return;
        }
        **self.record.lock_ignore_poison() = now;
        self.ledger.retire_record(&was);
        self.ledger.written().await;
    }

    /// The record as it is now.
    pub(super) fn record(&self) -> Record {
        self.record.lock_ignore_poison().clone()
    }
}

/// The item has the name its record gives, and `state`'s operation names it in its last event: the
/// record goes once that's out.
pub(crate) fn retire_once_told(state: &WriteOperationState, tracked: TrackedRecord<AppPathBuf>) {
    tracked.absolute.unlist(state);
    let ledger = Ledger::of(state).clone();
    state.once_told(move || ledger.retire_record(&tracked.record));
}

impl Ledger {
    /// Records `record`, and waits until the writer has tried its line.
    pub(super) async fn record_and_wait(&self, record: &Record) -> OnDisk {
        let (done, reached) = tokio::sync::oneshot::channel();
        let answered = self.record_confirmed(record, move |written| {
            let _ = done.send(written);
        });
        match answered {
            Some(on_disk) => on_disk,
            // An Err means the writer is gone with the line still queued.
            None => match reached.await {
                Ok(true) => OnDisk::Written,
                Ok(false) | Err(_) => OnDisk::Missing,
            },
        }
    }

    /// Waits until the writer is through everything queued so far.
    async fn written(&self) {
        let (done, reached) = tokio::sync::oneshot::channel();
        let queued = self.store().log.as_ref().is_some_and(|log| {
            log.barrier(move || {
                let _ = done.send(());
            })
        });
        if queued {
            // An Err means the writer is gone, and there is nothing left to wait for.
            let _ = reached.await;
        }
    }
}
