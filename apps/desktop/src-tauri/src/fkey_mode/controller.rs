//! The flip-and-restore rule, over three seams so no test ever touches the real keyboard mode:
//! the HID system ([`FunctionKeyHid`]), the on-disk record of a flip ([`FlipLedger`]), and the
//! guard process that restores when Cmdr dies ([`RestoreGuard`]).
//!
//! Crash safety is the whole design (`../CLAUDE.md`): nothing flips unless the guard runs AND the
//! record is on disk first, and a restore that fails keeps the record so someone retries it.

use std::io;

use serde::{Deserialize, Serialize};

const LOG_TARGET: &str = "fkey_mode";

/// The live F-key mode, IOKit's `HIDFKeyMode`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) enum FunctionKeyMode {
    /// `0`: the F-row sends brightness, volume, and friends; Fn gives F1–F12. The macOS default.
    Media,
    /// `1`: the F-row sends F1–F12; Fn gives the media keys.
    Standard,
}

impl FunctionKeyMode {
    /// `None` for a value Cmdr doesn't know, which it then never touches.
    pub(crate) fn from_raw(raw: u32) -> Option<Self> {
        match raw {
            0 => Some(Self::Media),
            1 => Some(Self::Standard),
            _ => None,
        }
    }

    pub(crate) fn raw(self) -> u32 {
        match self {
            Self::Media => 0,
            Self::Standard => 1,
        }
    }
}

/// IOKit refused a write; carries its `kern_return_t` for the log.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
#[error("the HID system refused the write (kern_return_t {0:#x})")]
pub(crate) struct HidWriteError(pub i32);

/// The live mode, as the HID system holds it.
pub(crate) trait FunctionKeyHid {
    /// The live mode, `None` when it can't be read or holds a value Cmdr doesn't know.
    fn read(&self) -> Option<FunctionKeyMode>;
    fn write(&self, mode: FunctionKeyMode) -> Result<(), HidWriteError>;
}

/// What a flip left on disk: enough for the guard or the next launch to undo it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct FlipRecord {
    /// The mode the person had before the flip.
    pub restore_to: FunctionKeyMode,
    /// `kern.bootsessionuuid` at the flip. A different boot reloaded the person's own preference,
    /// so the flip is gone and the record is stale.
    pub boot_session: Option<String>,
}

/// The on-disk record of a flip in force.
pub(crate) trait FlipLedger {
    fn load(&self) -> Option<FlipRecord>;
    fn save(&self, record: &FlipRecord) -> io::Result<()>;
    fn clear(&self) -> io::Result<()>;
}

/// The process that restores the mode when Cmdr dies without a goodbye (`guard.rs`).
pub(crate) trait RestoreGuard {
    /// Starts the guard if it isn't running. `false` when it can't be started.
    fn ensure_running(&mut self) -> bool;
}

/// What one event did, for the log and the tests.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Step {
    /// Nothing to do: already in the wanted state.
    Unchanged,
    /// Media keys switched to standard.
    Flipped,
    /// The person's mode is back (or someone already put it back).
    Restored,
    /// The Mac already sends standard F-keys; nothing to flip, and nothing to restore later.
    AlreadyStandard,
    /// The live mode couldn't be read, so it stays as it is.
    Unreadable,
    /// The guard process didn't start, so no flip: a crash would leave the keyboard changed.
    NoGuard,
    /// The record didn't reach the disk, so no flip, for the same reason.
    NotRecorded,
    /// The HID system refused the flip.
    FlipFailed,
    /// The HID system refused the restore or couldn't be read; the record stays, and the next deactivation retries.
    RestoreFailed,
}

/// The rule: flip while Cmdr is active and the setting is on, restore otherwise.
pub(crate) struct Controller<H, L, G> {
    hid: H,
    ledger: L,
    guard: G,
    boot_session: Option<String>,
    enabled: bool,
    active: bool,
    /// Cmdr's flip is in force (or its restore failed and is owed).
    flipped: bool,
    /// The app is quitting: nothing flips again.
    shut_down: bool,
}

impl<H: FunctionKeyHid, L: FlipLedger, G: RestoreGuard> Controller<H, L, G> {
    pub(crate) fn new(hid: H, ledger: L, guard: G, boot_session: Option<String>, enabled: bool) -> Self {
        Self {
            hid,
            ledger,
            guard,
            boot_session,
            enabled,
            active: false,
            flipped: false,
            shut_down: false,
        }
    }

    /// Cmdr became the active app (`true`) or stopped being it.
    pub(crate) fn set_active(&mut self, active: bool) -> Step {
        self.active = active;
        self.reconcile()
    }

    /// The `keyboard.standardFunctionKeys` setting changed.
    pub(crate) fn set_enabled(&mut self, enabled: bool) -> Step {
        self.enabled = enabled;
        self.reconcile()
    }

    /// The app is quitting: restore, and refuse every later flip.
    pub(crate) fn shut_down(&mut self) -> Step {
        self.shut_down = true;
        self.reconcile()
    }

    /// The person's own mode: what they'd have outside Cmdr. Media while Cmdr holds it flipped.
    pub(crate) fn users_mode(&self) -> Option<FunctionKeyMode> {
        if self.flipped {
            return Some(FunctionKeyMode::Media);
        }
        self.hid.read()
    }

    fn reconcile(&mut self) -> Step {
        let want_flipped = self.enabled && self.active && !self.shut_down;
        match (want_flipped, self.flipped) {
            (true, false) => self.flip(),
            (false, true) => self.restore(),
            _ => Step::Unchanged,
        }
    }

    fn flip(&mut self) -> Step {
        match self.hid.read() {
            Some(FunctionKeyMode::Media) => {}
            Some(FunctionKeyMode::Standard) => return Step::AlreadyStandard,
            None => return Step::Unreadable,
        }
        if !self.guard.ensure_running() {
            return Step::NoGuard;
        }
        let record = FlipRecord {
            restore_to: FunctionKeyMode::Media,
            boot_session: self.boot_session.clone(),
        };
        if let Err(e) = self.ledger.save(&record) {
            log::warn!(target: LOG_TARGET, "Couldn't record the F-key flip, so not flipping: {e}");
            return Step::NotRecorded;
        }
        if let Err(e) = self.hid.write(FunctionKeyMode::Standard) {
            log::warn!(target: LOG_TARGET, "Couldn't switch to standard F-keys: {e}");
            clear_or_log(&self.ledger);
            return Step::FlipFailed;
        }
        self.flipped = true;
        Step::Flipped
    }

    fn restore(&mut self) -> Step {
        // On every failure below, keep `flipped` and the record: the next deactivation, the
        // guard, or the next launch retries.
        match self.hid.read() {
            Some(FunctionKeyMode::Standard) => {
                if let Err(e) = self.hid.write(FunctionKeyMode::Media) {
                    log::warn!(target: LOG_TARGET, "Couldn't put the media keys back: {e}");
                    return Step::RestoreFailed;
                }
            }
            // Someone else already put it back, and writing again would only risk overriding them.
            Some(FunctionKeyMode::Media) => {}
            // No evidence anyone put it back, so dropping the record could strand the flip.
            None => {
                log::warn!(target: LOG_TARGET, "Couldn't read the F-key mode to put the media keys back");
                return Step::RestoreFailed;
            }
        }
        clear_or_log(&self.ledger);
        self.flipped = false;
        Step::Restored
    }
}

/// How a leftover record was dealt with.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Recovery {
    /// No flip was left behind: the ordinary case.
    NothingRecorded,
    /// The record is from an earlier boot, which already reloaded the person's preference.
    OtherBoot,
    /// The mode was already back; the record went.
    AlreadyRestored,
    /// The leftover flip is undone.
    Restored,
    /// The HID system refused the write or couldn't be read; the record stays for the next try.
    RestoreFailed,
}

/// Undoes a flip a dead Cmdr left behind. Run by the guard process when Cmdr's end of its pipe
/// closes, and by each launch before anything can flip.
pub(crate) fn recover(hid: &impl FunctionKeyHid, ledger: &impl FlipLedger, boot_session: Option<&str>) -> Recovery {
    let Some(record) = ledger.load() else {
        return Recovery::NothingRecorded;
    };
    if let (Some(then), Some(now)) = (record.boot_session.as_deref(), boot_session)
        && then != now
    {
        clear_or_log(ledger);
        return Recovery::OtherBoot;
    }
    match hid.read() {
        Some(FunctionKeyMode::Standard) => {}
        Some(FunctionKeyMode::Media) => {
            clear_or_log(ledger);
            return Recovery::AlreadyRestored;
        }
        // Unreadable is no evidence the flip is gone: keep the record for the next try.
        None => return Recovery::RestoreFailed,
    }
    match hid.write(record.restore_to) {
        Ok(()) => {
            clear_or_log(ledger);
            Recovery::Restored
        }
        Err(e) => {
            log::warn!(target: LOG_TARGET, "Couldn't undo a leftover F-key flip: {e}");
            Recovery::RestoreFailed
        }
    }
}

fn clear_or_log(ledger: &impl FlipLedger) {
    if let Err(e) = ledger.clear() {
        log::warn!(target: LOG_TARGET, "Couldn't remove the F-key flip record: {e}");
    }
}
