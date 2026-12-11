//! The guard: a second copy of Cmdr's own binary that restores the F-key mode when Cmdr dies
//! without restoring it itself (a crash, a force quit, `kill -9`).
//!
//! Started on the first flip of a session, and only then, so someone who never turns the setting
//! on never pays for it. It blocks reading its stdin, a pipe whose only write end Cmdr holds. The
//! kernel closes that end however Cmdr goes, so EOF means "Cmdr is gone"; the guard then runs the
//! same [`recover`] as a launch: if the flip record is still on disk, Cmdr didn't restore, so it
//! does. A graceful quit restores and deletes the record first, and the guard finds nothing to do.
//!
//! It branches off at the very top of `run()` (`run_if_requested`), before any Tauri, AppKit, or
//! logger setup: no window, no Dock tile, no log file of its own.

use std::ffi::OsStr;
use std::io::Read;
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};

use super::controller::{RestoreGuard, recover};
use super::ledger::FileLedger;
use super::{SystemHid, platform};

/// The first argument that turns a Cmdr launch into a guard; the second is the flip record's path.
pub(crate) const GUARD_FLAG: &str = "--cmdr-fkey-mode-guard";

/// Runs the guard and returns its exit code when this process was started as one, `None` for an
/// ordinary launch. Call first thing in `run()`.
pub(crate) fn run_if_requested() -> Option<i32> {
    let mut args = std::env::args_os().skip(1);
    if args.next().as_deref() != Some(OsStr::new(GUARD_FLAG)) {
        return None;
    }
    let record_path = PathBuf::from(args.next()?);
    platform::close_inherited_descriptors();
    wait_for_parent_to_go();
    // Nothing logs here: the guard has no logger, and Cmdr's log file belongs to Cmdr.
    let _outcome = recover(
        &SystemHid,
        &FileLedger::new(record_path),
        platform::boot_session().as_deref(),
    );
    Some(0)
}

/// Blocks until every write end of stdin closes, which is when Cmdr exits.
fn wait_for_parent_to_go() {
    let mut stdin = std::io::stdin().lock();
    let mut buffer = [0u8; 64];
    loop {
        match stdin.read(&mut buffer) {
            Ok(0) => return,
            Ok(_) => {}
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => {}
            Err(_) => return,
        }
    }
}

/// Starts the guard on demand and keeps its pipe open for the rest of the session.
pub(crate) struct ProcessGuard {
    record_path: PathBuf,
    child: Option<Child>,
}

impl ProcessGuard {
    pub(crate) fn new(record_path: PathBuf) -> Self {
        Self {
            record_path,
            child: None,
        }
    }

    fn spawn(&self) -> std::io::Result<Child> {
        let exe = std::env::current_exe()?;
        let mut command = Command::new(exe);
        command
            .arg(GUARD_FLAG)
            .arg(&self.record_path)
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::null());
        platform::detach_guard(&mut command);
        command.spawn()
    }
}

impl RestoreGuard for ProcessGuard {
    fn ensure_running(&mut self) -> bool {
        if let Some(child) = self.child.as_mut() {
            match child.try_wait() {
                Ok(None) => return true,
                Ok(Some(status)) => {
                    log::warn!(target: "fkey_mode", "The F-key guard exited early ({status}); starting another");
                }
                Err(e) => log::warn!(target: "fkey_mode", "Couldn't check on the F-key guard: {e}"),
            }
        }
        match self.spawn() {
            Ok(child) => {
                log::debug!(target: "fkey_mode", "Started the F-key guard (pid {})", child.id());
                // Holding the `Child` holds its stdin: the pipe's only write end.
                self.child = Some(child);
                true
            }
            Err(e) => {
                log::warn!(target: "fkey_mode", "Couldn't start the F-key guard, so F-keys stay as they are: {e}");
                self.child = None;
                false
            }
        }
    }
}
