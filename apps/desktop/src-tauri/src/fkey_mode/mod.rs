//! Standard F-keys while Cmdr is the active app (`keyboard.standardFunctionKeys`, #1932).
//!
//! Many Macs send media keys from the F-row unless Fn is held, and Cmdr leans on F3–F8. While Cmdr
//! is active and the setting is on, this switches the LIVE mode to standard F-keys, and puts it
//! back the moment Cmdr stops being active, quits, or dies. The rule is `controller.rs`; this file
//! is the one worker thread that owns it, so every event lands in order and nothing touches IOKit
//! or the disk on the main thread. See `CLAUDE.md`.

mod controller;
#[cfg(test)]
#[path = "controller_tests.rs"]
mod controller_tests;
pub(crate) mod guard;
mod ledger;
mod platform;

use std::sync::OnceLock;
use std::sync::mpsc::{self, Receiver, Sender, SyncSender};
use std::time::Duration;

use serde::Serialize;
use tauri::{AppHandle, Runtime};

use controller::{Controller, FunctionKeyHid, FunctionKeyMode, HidWriteError, Recovery, Step, recover};
use guard::ProcessGuard;
use ledger::{FLIP_RECORD_FILE, FileLedger};

const LOG_TARGET: &str = "fkey_mode";

/// How long quitting waits for the restore. It's one IOKit call and a file delete; the bound is
/// for a wedged worker, and the guard restores if this runs out.
const EXIT_RESTORE_TIMEOUT: Duration = Duration::from_millis(1500);

/// The person's own F-key mode, for the one-time prompt: what they have outside Cmdr.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub enum UsersFunctionKeyMode {
    /// The F-row sends media keys: the prompt has something to offer.
    Media,
    /// The F-row already sends F1–F12.
    Standard,
    /// No answer: another OS, a mode Cmdr doesn't know, or a worker that didn't reply.
    Unknown,
}

/// The live mode through this OS's arm.
pub(crate) struct SystemHid;

impl FunctionKeyHid for SystemHid {
    fn read(&self) -> Option<FunctionKeyMode> {
        platform::read_mode().and_then(FunctionKeyMode::from_raw)
    }

    fn write(&self, mode: FunctionKeyMode) -> Result<(), HidWriteError> {
        platform::write_mode(mode.raw()).map_err(HidWriteError)
    }
}

enum Message {
    Active(bool),
    Enabled(bool),
    UsersMode(SyncSender<Option<FunctionKeyMode>>),
    ShutDown(SyncSender<()>),
}

static WORKER: OnceLock<Sender<Message>> = OnceLock::new();

/// Undoes whatever an earlier session left flipped, then follows app activation. Call once from
/// the setup hook, on the main thread, with the stored setting. A no-op where the OS has no mode
/// to switch.
pub(crate) fn start<R: Runtime>(app: &AppHandle<R>, enabled: bool) {
    if !platform::is_supported() {
        return;
    }
    let data_dir = match crate::config::resolved_app_data_dir(app) {
        Ok(dir) => dir,
        Err(e) => {
            log::warn!(target: LOG_TARGET, "No data dir, so F-keys stay as they are: {e}");
            return;
        }
    };
    let record_path = data_dir.join(FLIP_RECORD_FILE);
    let (sender, receiver) = mpsc::channel();
    if WORKER.set(sender).is_err() {
        return;
    }
    let spawned = std::thread::Builder::new()
        .name("fkey-mode".into())
        .spawn(move || run_worker(&receiver, record_path, enabled));
    if let Err(e) = spawned {
        log::warn!(target: LOG_TARGET, "Couldn't start the F-key worker, so F-keys stay as they are: {e}");
        return;
    }
    platform::observe_activation(on_activation_changed);
}

fn on_activation_changed(active: bool) {
    // `start` sets the worker before it installs this observer, so the send always has a taker.
    let _ = send(Message::Active(active));
}

/// The setting changed. Applies at once, whether or not Cmdr is active.
pub(crate) fn set_enabled(enabled: bool) {
    // No worker means an OS with nothing to switch, so there's nothing to tell the caller.
    let _ = send(Message::Enabled(enabled));
}

/// The person's own mode, read fresh (blocking, briefly).
pub(crate) fn users_mode() -> UsersFunctionKeyMode {
    let (reply, answer) = mpsc::sync_channel(1);
    if !send(Message::UsersMode(reply)) {
        return UsersFunctionKeyMode::Unknown;
    }
    match answer.recv_timeout(Duration::from_secs(1)) {
        Ok(Some(FunctionKeyMode::Media)) => UsersFunctionKeyMode::Media,
        Ok(Some(FunctionKeyMode::Standard)) => UsersFunctionKeyMode::Standard,
        _ => UsersFunctionKeyMode::Unknown,
    }
}

/// Quitting: restores before the process goes, and keeps anything later from flipping again.
/// Waits at most [`EXIT_RESTORE_TIMEOUT`]; past that, the guard restores once Cmdr is gone.
pub(crate) fn restore_on_exit() {
    let (reply, done) = mpsc::sync_channel(1);
    if send(Message::ShutDown(reply)) && done.recv_timeout(EXIT_RESTORE_TIMEOUT).is_err() {
        log::warn!(target: LOG_TARGET, "The F-key restore didn't finish before exit; the guard will do it");
    }
}

/// `false` when the worker never started (another OS, or setup failed).
fn send(message: Message) -> bool {
    WORKER.get().is_some_and(|worker| worker.send(message).is_ok())
}

fn run_worker(messages: &Receiver<Message>, record_path: std::path::PathBuf, enabled: bool) {
    let boot_session = platform::boot_session();
    let ledger = FileLedger::new(record_path.clone());
    // Before the first message: a flip a crashed session left must be undone before this one
    // reads the mode, or it would read the leftover "standard" as the person's own.
    match recover(&SystemHid, &ledger, boot_session.as_deref()) {
        Recovery::NothingRecorded => {}
        outcome => log::info!(target: LOG_TARGET, "A previous session left an F-key flip record: {outcome:?}"),
    }
    let mut controller = Controller::new(SystemHid, ledger, ProcessGuard::new(record_path), boot_session, enabled);
    for message in messages {
        let step = match message {
            Message::Active(active) => controller.set_active(active),
            Message::Enabled(enabled) => controller.set_enabled(enabled),
            Message::UsersMode(reply) => {
                let _ = reply.send(controller.users_mode()); // the asker may have timed out
                continue;
            }
            Message::ShutDown(reply) => {
                let step = controller.shut_down();
                log::debug!(target: LOG_TARGET, "F-keys at exit: {step:?}");
                let _ = reply.send(()); // the exit may have stopped waiting
                continue;
            }
        };
        if step != Step::Unchanged {
            log::debug!(target: LOG_TARGET, "F-keys: {step:?}");
        }
    }
}
