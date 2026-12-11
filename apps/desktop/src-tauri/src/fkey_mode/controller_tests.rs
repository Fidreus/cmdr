//! The flip-and-restore rule against fakes: no test here touches the real keyboard mode.

use std::cell::{Cell, RefCell};
use std::io;

use super::controller::{
    Controller, FlipLedger, FlipRecord, FunctionKeyHid, FunctionKeyMode, HidWriteError, Recovery, RestoreGuard, Step,
    recover,
};

const BOOT: &str = "boot-a";

/// The live keyboard mode, as the HID system would hold it.
struct FakeHid {
    mode: Cell<Option<FunctionKeyMode>>,
    refuse_writes: Cell<bool>,
    writes: Cell<u32>,
}

impl FakeHid {
    fn at(mode: FunctionKeyMode) -> Self {
        Self {
            mode: Cell::new(Some(mode)),
            refuse_writes: Cell::new(false),
            writes: Cell::new(0),
        }
    }

    fn unreadable() -> Self {
        Self {
            mode: Cell::new(None),
            refuse_writes: Cell::new(false),
            writes: Cell::new(0),
        }
    }

    fn mode(&self) -> Option<FunctionKeyMode> {
        self.mode.get()
    }
}

impl FunctionKeyHid for &FakeHid {
    fn read(&self) -> Option<FunctionKeyMode> {
        self.mode.get()
    }

    fn write(&self, mode: FunctionKeyMode) -> Result<(), HidWriteError> {
        if self.refuse_writes.get() {
            return Err(HidWriteError(-1));
        }
        self.writes.set(self.writes.get() + 1);
        self.mode.set(Some(mode));
        Ok(())
    }
}

#[derive(Default)]
struct FakeLedger {
    record: RefCell<Option<FlipRecord>>,
    refuse_saves: Cell<bool>,
}

impl FakeLedger {
    fn holding(record: FlipRecord) -> Self {
        Self {
            record: RefCell::new(Some(record)),
            refuse_saves: Cell::new(false),
        }
    }

    fn record(&self) -> Option<FlipRecord> {
        self.record.borrow().clone()
    }
}

impl FlipLedger for &FakeLedger {
    fn load(&self) -> Option<FlipRecord> {
        self.record.borrow().clone()
    }

    fn save(&self, record: &FlipRecord) -> io::Result<()> {
        if self.refuse_saves.get() {
            return Err(io::Error::other("disk full"));
        }
        *self.record.borrow_mut() = Some(record.clone());
        Ok(())
    }

    fn clear(&self) -> io::Result<()> {
        *self.record.borrow_mut() = None;
        Ok(())
    }
}

struct FakeGuard {
    starts: bool,
    asked: Cell<u32>,
}

impl FakeGuard {
    fn working() -> Self {
        Self {
            starts: true,
            asked: Cell::new(0),
        }
    }

    fn broken() -> Self {
        Self {
            starts: false,
            asked: Cell::new(0),
        }
    }
}

impl RestoreGuard for &FakeGuard {
    fn ensure_running(&mut self) -> bool {
        self.asked.set(self.asked.get() + 1);
        self.starts
    }
}

fn record() -> FlipRecord {
    FlipRecord {
        restore_to: FunctionKeyMode::Media,
        boot_session: Some(BOOT.to_string()),
    }
}

fn controller<'a>(
    hid: &'a FakeHid,
    ledger: &'a FakeLedger,
    guard: &'a FakeGuard,
    enabled: bool,
) -> Controller<&'a FakeHid, &'a FakeLedger, &'a FakeGuard> {
    Controller::new(hid, ledger, guard, Some(BOOT.to_string()), enabled)
}

// ── Flipping ─────────────────────────────────────────────────────────────────

#[test]
fn activating_with_the_setting_on_flips_media_keys_to_standard_and_records_it() {
    let (hid, ledger, guard) = (
        FakeHid::at(FunctionKeyMode::Media),
        FakeLedger::default(),
        FakeGuard::working(),
    );
    let mut c = controller(&hid, &ledger, &guard, true);

    assert_eq!(c.set_active(true), Step::Flipped);
    assert_eq!(hid.mode(), Some(FunctionKeyMode::Standard));
    assert_eq!(ledger.record(), Some(record()));
}

#[test]
fn deactivating_puts_media_keys_back_and_clears_the_record() {
    let (hid, ledger, guard) = (
        FakeHid::at(FunctionKeyMode::Media),
        FakeLedger::default(),
        FakeGuard::working(),
    );
    let mut c = controller(&hid, &ledger, &guard, true);
    c.set_active(true);

    assert_eq!(c.set_active(false), Step::Restored);
    assert_eq!(hid.mode(), Some(FunctionKeyMode::Media));
    assert_eq!(ledger.record(), None);
}

#[test]
fn a_mac_already_on_standard_keys_is_left_alone_and_not_restored_later() {
    let (hid, ledger, guard) = (
        FakeHid::at(FunctionKeyMode::Standard),
        FakeLedger::default(),
        FakeGuard::working(),
    );
    let mut c = controller(&hid, &ledger, &guard, true);

    assert_eq!(c.set_active(true), Step::AlreadyStandard);
    assert_eq!(c.set_active(false), Step::Unchanged);
    assert_eq!(hid.mode(), Some(FunctionKeyMode::Standard));
    assert_eq!(hid.writes.get(), 0);
    assert_eq!(ledger.record(), None);
}

#[test]
fn the_mode_is_read_fresh_on_every_activation() {
    // The person switched System Settings to standard keys while Cmdr was in the background.
    let (hid, ledger, guard) = (
        FakeHid::at(FunctionKeyMode::Media),
        FakeLedger::default(),
        FakeGuard::working(),
    );
    let mut c = controller(&hid, &ledger, &guard, true);
    c.set_active(true);
    c.set_active(false);
    hid.mode.set(Some(FunctionKeyMode::Standard));

    assert_eq!(c.set_active(true), Step::AlreadyStandard);
    assert_eq!(c.set_active(false), Step::Unchanged);
    assert_eq!(hid.mode(), Some(FunctionKeyMode::Standard));
}

#[test]
fn nothing_flips_while_the_setting_is_off() {
    let (hid, ledger, guard) = (
        FakeHid::at(FunctionKeyMode::Media),
        FakeLedger::default(),
        FakeGuard::working(),
    );
    let mut c = controller(&hid, &ledger, &guard, false);

    assert_eq!(c.set_active(true), Step::Unchanged);
    assert_eq!(hid.mode(), Some(FunctionKeyMode::Media));
    assert_eq!(
        guard.asked.get(),
        0,
        "no guard process for someone who never turned this on"
    );
}

#[test]
fn turning_the_setting_on_while_active_flips_at_once_and_off_restores_at_once() {
    let (hid, ledger, guard) = (
        FakeHid::at(FunctionKeyMode::Media),
        FakeLedger::default(),
        FakeGuard::working(),
    );
    let mut c = controller(&hid, &ledger, &guard, false);
    c.set_active(true);

    assert_eq!(c.set_enabled(true), Step::Flipped);
    assert_eq!(hid.mode(), Some(FunctionKeyMode::Standard));
    assert_eq!(c.set_enabled(false), Step::Restored);
    assert_eq!(hid.mode(), Some(FunctionKeyMode::Media));
}

#[test]
fn a_repeated_activation_is_a_no_op() {
    let (hid, ledger, guard) = (
        FakeHid::at(FunctionKeyMode::Media),
        FakeLedger::default(),
        FakeGuard::working(),
    );
    let mut c = controller(&hid, &ledger, &guard, true);
    c.set_active(true);

    assert_eq!(c.set_active(true), Step::Unchanged);
    assert_eq!(hid.writes.get(), 1);
}

#[test]
fn an_unreadable_mode_never_flips() {
    let (hid, ledger, guard) = (FakeHid::unreadable(), FakeLedger::default(), FakeGuard::working());
    let mut c = controller(&hid, &ledger, &guard, true);

    assert_eq!(c.set_active(true), Step::Unreadable);
    assert_eq!(hid.writes.get(), 0);
    assert_eq!(ledger.record(), None);
}

// ── Crash safety ─────────────────────────────────────────────────────────────

#[test]
fn no_guard_process_means_no_flip() {
    // A crash with no guard and no relaunch would leave the keyboard changed for good.
    let (hid, ledger, guard) = (
        FakeHid::at(FunctionKeyMode::Media),
        FakeLedger::default(),
        FakeGuard::broken(),
    );
    let mut c = controller(&hid, &ledger, &guard, true);

    assert_eq!(c.set_active(true), Step::NoGuard);
    assert_eq!(hid.mode(), Some(FunctionKeyMode::Media));
    assert_eq!(ledger.record(), None);
}

#[test]
fn no_record_on_disk_means_no_flip() {
    let (hid, ledger, guard) = (
        FakeHid::at(FunctionKeyMode::Media),
        FakeLedger::default(),
        FakeGuard::working(),
    );
    ledger.refuse_saves.set(true);
    let mut c = controller(&hid, &ledger, &guard, true);

    assert_eq!(c.set_active(true), Step::NotRecorded);
    assert_eq!(hid.mode(), Some(FunctionKeyMode::Media));
}

#[test]
fn a_refused_flip_leaves_no_record_behind() {
    // The record goes down BEFORE the write (a crash between the two must leave a record of a
    // flip that maybe happened, never a flip with no record), so a refused write has to take it
    // back up.
    let (hid, ledger, guard) = (
        FakeHid::at(FunctionKeyMode::Media),
        FakeLedger::default(),
        FakeGuard::working(),
    );
    hid.refuse_writes.set(true);
    let mut c = controller(&hid, &ledger, &guard, true);

    assert_eq!(c.set_active(true), Step::FlipFailed);
    assert_eq!(hid.mode(), Some(FunctionKeyMode::Media));
    assert_eq!(
        ledger.record(),
        None,
        "a flip that didn't happen leaves no record behind"
    );
}

#[test]
fn a_failed_restore_keeps_the_record_and_retries_on_the_next_deactivation() {
    let (hid, ledger, guard) = (
        FakeHid::at(FunctionKeyMode::Media),
        FakeLedger::default(),
        FakeGuard::working(),
    );
    let mut c = controller(&hid, &ledger, &guard, true);
    c.set_active(true);
    hid.refuse_writes.set(true);

    assert_eq!(c.set_active(false), Step::RestoreFailed);
    assert_eq!(
        ledger.record(),
        Some(record()),
        "the guard and the next launch still know to restore"
    );

    hid.refuse_writes.set(false);
    assert_eq!(c.set_active(true), Step::Unchanged, "still flipped, nothing to do");
    assert_eq!(c.set_active(false), Step::Restored);
    assert_eq!(hid.mode(), Some(FunctionKeyMode::Media));
    assert_eq!(ledger.record(), None);
}

#[test]
fn a_mode_someone_else_already_put_back_is_not_written_again() {
    let (hid, ledger, guard) = (
        FakeHid::at(FunctionKeyMode::Media),
        FakeLedger::default(),
        FakeGuard::working(),
    );
    let mut c = controller(&hid, &ledger, &guard, true);
    c.set_active(true);
    hid.mode.set(Some(FunctionKeyMode::Media));

    assert_eq!(c.set_active(false), Step::Restored);
    assert_eq!(hid.writes.get(), 1, "only the flip wrote");
    assert_eq!(ledger.record(), None);
}

#[test]
fn a_mode_unreadable_at_restore_keeps_the_record_and_retries() {
    // Unreadable is no evidence that anyone put it back: dropping the record here could strand
    // the person on standard F-keys with nothing left to undo it.
    let (hid, ledger, guard) = (
        FakeHid::at(FunctionKeyMode::Media),
        FakeLedger::default(),
        FakeGuard::working(),
    );
    let mut c = controller(&hid, &ledger, &guard, true);
    c.set_active(true);
    hid.mode.set(None);

    assert_eq!(c.set_active(false), Step::RestoreFailed);
    assert_eq!(ledger.record(), Some(record()));

    hid.mode.set(Some(FunctionKeyMode::Standard));
    assert_eq!(c.set_active(true), Step::Unchanged, "still flipped, nothing to do");
    assert_eq!(c.set_active(false), Step::Restored);
    assert_eq!(hid.mode(), Some(FunctionKeyMode::Media));
    assert_eq!(ledger.record(), None);
}

#[test]
fn quitting_restores_and_nothing_flips_after_it() {
    let (hid, ledger, guard) = (
        FakeHid::at(FunctionKeyMode::Media),
        FakeLedger::default(),
        FakeGuard::working(),
    );
    let mut c = controller(&hid, &ledger, &guard, true);
    c.set_active(true);

    assert_eq!(c.shut_down(), Step::Restored);
    assert_eq!(hid.mode(), Some(FunctionKeyMode::Media));
    assert_eq!(ledger.record(), None);

    // An activation the event loop still delivers on the way out must not flip again.
    assert_eq!(c.set_active(false), Step::Unchanged);
    assert_eq!(c.set_active(true), Step::Unchanged);
    assert_eq!(c.set_enabled(true), Step::Unchanged);
    assert_eq!(hid.mode(), Some(FunctionKeyMode::Media));
}

#[test]
fn the_persons_own_mode_is_media_while_cmdr_holds_it_flipped() {
    let (hid, ledger, guard) = (
        FakeHid::at(FunctionKeyMode::Media),
        FakeLedger::default(),
        FakeGuard::working(),
    );
    let mut c = controller(&hid, &ledger, &guard, true);
    c.set_active(true);

    assert_eq!(c.users_mode(), Some(FunctionKeyMode::Media));
    c.set_active(false);
    assert_eq!(c.users_mode(), Some(FunctionKeyMode::Media));
    hid.mode.set(Some(FunctionKeyMode::Standard));
    assert_eq!(c.users_mode(), Some(FunctionKeyMode::Standard));
}

// ── Recovery (next launch, and the guard process) ────────────────────────────

#[test]
fn recovery_restores_a_flip_a_crash_left_behind() {
    let (hid, ledger) = (FakeHid::at(FunctionKeyMode::Standard), FakeLedger::holding(record()));

    assert_eq!(recover(&&hid, &&ledger, Some(BOOT)), Recovery::Restored);
    assert_eq!(hid.mode(), Some(FunctionKeyMode::Media));
    assert_eq!(ledger.record(), None);
}

#[test]
fn recovery_with_no_record_touches_nothing() {
    let (hid, ledger) = (FakeHid::at(FunctionKeyMode::Standard), FakeLedger::default());

    assert_eq!(recover(&&hid, &&ledger, Some(BOOT)), Recovery::NothingRecorded);
    assert_eq!(hid.writes.get(), 0);
}

#[test]
fn recovery_after_a_restart_drops_the_record_without_writing() {
    // A reboot reloads the mode from the person's own preference, so the flip is already gone,
    // and a "standard" now is their choice, made since.
    let (hid, ledger) = (FakeHid::at(FunctionKeyMode::Standard), FakeLedger::holding(record()));

    assert_eq!(recover(&&hid, &&ledger, Some("boot-b")), Recovery::OtherBoot);
    assert_eq!(hid.mode(), Some(FunctionKeyMode::Standard));
    assert_eq!(ledger.record(), None);
}

#[test]
fn recovery_when_the_mode_is_already_media_only_drops_the_record() {
    let (hid, ledger) = (FakeHid::at(FunctionKeyMode::Media), FakeLedger::holding(record()));

    assert_eq!(recover(&&hid, &&ledger, Some(BOOT)), Recovery::AlreadyRestored);
    assert_eq!(hid.writes.get(), 0);
    assert_eq!(ledger.record(), None);
}

#[test]
fn a_recovery_that_cant_write_keeps_the_record_for_the_next_try() {
    let (hid, ledger) = (FakeHid::at(FunctionKeyMode::Standard), FakeLedger::holding(record()));
    hid.refuse_writes.set(true);

    assert_eq!(recover(&&hid, &&ledger, Some(BOOT)), Recovery::RestoreFailed);
    assert_eq!(ledger.record(), Some(record()));
}

#[test]
fn a_recovery_that_cant_read_the_mode_keeps_the_record_and_writes_nothing() {
    let (hid, ledger) = (FakeHid::unreadable(), FakeLedger::holding(record()));

    assert_eq!(recover(&&hid, &&ledger, Some(BOOT)), Recovery::RestoreFailed);
    assert_eq!(hid.writes.get(), 0);
    assert_eq!(ledger.record(), Some(record()));
}

#[test]
fn recovery_with_an_unknown_boot_still_restores() {
    // A boot id we couldn't read is no evidence of a restart; restoring is the safe side.
    let (hid, ledger) = (FakeHid::at(FunctionKeyMode::Standard), FakeLedger::holding(record()));

    assert_eq!(recover(&&hid, &&ledger, None), Recovery::Restored);
    assert_eq!(hid.mode(), Some(FunctionKeyMode::Media));
}

#[test]
fn raw_modes_map_to_the_two_known_values_only() {
    assert_eq!(FunctionKeyMode::from_raw(0), Some(FunctionKeyMode::Media));
    assert_eq!(FunctionKeyMode::from_raw(1), Some(FunctionKeyMode::Standard));
    assert_eq!(FunctionKeyMode::from_raw(2), None);
    assert_eq!(FunctionKeyMode::Media.raw(), 0);
    assert_eq!(FunctionKeyMode::Standard.raw(), 1);
}
