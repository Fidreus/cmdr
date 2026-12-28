//! An item on its way to a ` (recovered)` name. The person hears of that name only once the item has
//! it (from the sweep's notice, or the operation's last event), so the ledger says it first:
//! [`Keeping::at`] writes the name down before the item moves there, and the record goes once the
//! person was told ([`retire_once_told`]). A launch that finds such a record with its item moved
//! tells them (`in_flight_sweep_kept.rs`).

use std::path::Path;

use cmdr_fs::app_path::AppNameBuf;
use cmdr_fs::ignore_poison::IgnorePoison;
use futures_util::future::BoxFuture;

use super::super::carry::SayFirst;
use super::super::state::WriteOperationState;
use super::super::sync_primitives::mpsc;
use super::records::Listed;
use super::{ItemKind, Ledger, OnDisk, Record, Store, TrackedItem, TrackedRecord};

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
    pub(crate) fn of<A>(state: &'a WriteOperationState, tracked: &'a mut TrackedRecord<A>) -> Self {
        Self::new(Ledger::of(state), &mut tracked.record)
    }

    /// The item is about to be moved to `name`, beside its own: on disk before this resolves, with
    /// nothing left there of the name tried before. A ledger that can't write it changes nothing,
    /// and the move goes ahead all the same.
    pub(crate) async fn at(&self, name: Option<String>) {
        let Some((was, now)) = self.renamed(name) else {
            return;
        };
        // The new line first, so no moment has neither.
        let on_disk = self.ledger.record_and_wait(&now).await;
        if self.replace(was, now, on_disk) {
            self.ledger.written().await;
        }
    }

    /// [`Self::at`] for the local engine, whose `name` is the whole path. Blocks until it's on disk.
    pub(crate) fn at_local(&self, name: &Path) {
        let Some((was, now)) = self.renamed(local_name(name)) else {
            return;
        };
        let on_disk = self.ledger.record_and_block(&now);
        if self.replace(was, now, on_disk) {
            self.ledger.flush_log();
        }
    }

    /// The record as it was, and as it is with `name`. `None` where that's the same.
    fn renamed(&self, name: Option<String>) -> Option<(Record, Record)> {
        let was = self.record();
        let mut now = was.clone();
        let Record::Tracked(item) = &mut now else {
            return None;
        };
        item.kept_name = name;
        (now != was).then_some((was, now))
    }

    /// Puts `now` in `was`' place, its line being `on_disk`. `false` when that's not so, and `was`
    /// stays.
    fn replace(&self, was: Record, now: Record, on_disk: OnDisk) -> bool {
        if on_disk == OnDisk::Missing {
            self.ledger.retire_record(&now);
            return false;
        }
        **self.record.lock_ignore_poison() = now;
        self.ledger.retire_record(&was);
        true
    }

    /// The record as it is now.
    pub(super) fn record(&self) -> Record {
        self.record.lock_ignore_poison().clone()
    }
}

impl SayFirst for Keeping<'_> {
    fn say_first(&self, name: Option<String>) -> BoxFuture<'_, ()> {
        Box::pin(self.at(name))
    }
}

/// The item has the name its record gives, and `state`'s operation names it in its last event: the
/// record goes once that's out.
pub(crate) fn retire_once_told<A: Listed>(state: &WriteOperationState, tracked: TrackedRecord<A>) {
    tracked.absolute.unlist(state);
    let ledger = Ledger::of(state).clone();
    state.once_told(move || ledger.retire_record(&tracked.record));
}

/// The last name of a path on this machine, as a record gives it. `None` for one it can't spell.
pub(super) fn local_name(path: &Path) -> Option<String> {
    let name = AppNameBuf::from_native_os(path.file_name()?).ok()?;
    Some(name.wire().into_owned())
}

impl Store {
    /// The other records of `record`'s item that differ from it in nothing an earlier build reads
    /// ([`TrackedItem::reads_like`]).
    pub(super) fn alike<'a>(&'a self, record: &'a Record) -> impl Iterator<Item = &'a Record> {
        let item = match record {
            // A temp has only the one record, and this runs for every file of a copy.
            Record::Tracked(item) if !matches!(item.kind, ItemKind::Temp) => Some(item),
            Record::Tracked(_) | Record::Legacy(_) => None,
        };
        item.into_iter().flat_map(|item| {
            // They sort side by side: the fields that may differ come last.
            let first = Record::Tracked(TrackedItem {
                turn: 0,
                kept_name: None,
                ..item.clone()
            });
            self.recorded
                .range(first..)
                .take_while(|other| matches!(other, Record::Tracked(other) if item.reads_like(other)))
        })
    }
}

impl Ledger {
    /// Records `record`, and blocks until the writer has tried its line.
    pub(super) fn record_and_block(&self, record: &Record) -> OnDisk {
        let (done, reached) = mpsc::sync_channel(1);
        let answered = self.record_confirmed(record, move |written| {
            let _ = done.send(written);
        });
        answered.unwrap_or_else(|| match reached.recv() {
            Ok(true) => OnDisk::Written,
            // An Err means the writer is gone with the line still queued.
            Ok(false) | Err(_) => OnDisk::Missing,
        })
    }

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
