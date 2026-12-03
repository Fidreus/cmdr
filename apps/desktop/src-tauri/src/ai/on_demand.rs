//! Loading the local model when an AI request needs it, and unloading it when nobody does.
//!
//! Every request to the on-device server holds a [`LocalLease`] for as long as it runs (a
//! streaming reply until its stream drops). [`acquire`] hands one out once the server answers,
//! starting it first when it's down, and every request that arrives during a load waits on that
//! ONE start. After the last lease ends, [`watch_idle`] unloads the server once
//! [`IDLE_UNLOAD_AFTER`] passes without a new one, when `ai.localUnloadWhenIdle` is on.
//!
//! The state lives in `ManagerState` (`state.rs`), under the one `MANAGER` lock, so a lease and
//! an unload can never interleave: the watcher decides and stops in a single critical section.
//! The functions here take that lock as a parameter (production passes `&MANAGER`), so tests run
//! against a private copy. See `ai/DETAILS.md` § Idle unload and on-demand load.

use super::client::AiError;
use super::process::is_child_running;
use super::server::{LocalAiError, forget_exited_server, stop_server};
use super::state::{ManagerState, is_fully_installed};
use crate::ignore_poison::IgnorePoison;
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::time::Instant;

/// How long the local model stays loaded without an AI request before it's unloaded.
pub(super) const IDLE_UNLOAD_AFTER: Duration = Duration::from_secs(5 * 60);

/// The lock the lifecycle runs under: `&MANAGER` in production, a private one in tests.
pub(super) type ManagerLock = &'static Mutex<Option<ManagerState>>;

/// The server's lifecycle events, as the webviews hear them (`ai-starting`, `ai-server-ready`,
/// `ai-server-down`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum ServerEvent {
    Starting,
    Ready,
    Down,
}

/// Sends a [`ServerEvent`] to the webviews. Built by `manager::init` around the app handle, so
/// paths with no handle (a request's on-demand load, the idle watcher) can still announce.
pub(super) type ServerEvents = Arc<dyn Fn(ServerEvent) + Send + Sync>;

/// Sends `event` if anyone listens. Call it outside the `MANAGER` lock.
pub(super) fn announce(events: Option<&ServerEvents>, event: ServerEvent) {
    if let Some(events) = events {
        // allowed-discarded-outcome: a `Fn(ServerEvent)` returns `()`; the check matched the name `events`
        events(event);
    }
}

/// What the local server is doing, as Settings > AI shows it on its Server row.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub enum LocalServerState {
    /// The model isn't on disk (yet): never downloaded, mid-download, or deleted.
    NotInstalled,
    /// The person pressed Stop, or another provider is picked. Nothing loads it until Start.
    Stopped,
    /// The last start didn't work. Nothing loads it until Start, so a broken model isn't
    /// relaunched on every request.
    Failed,
    /// Not in memory, and the next AI request loads it.
    Unloaded,
    /// Starting up: the process runs, its health check hasn't passed yet.
    Loading,
    /// Loaded and answering.
    Running,
}

impl LocalServerState {
    /// Whether an AI request can be served: right away, after the load in progress, or after
    /// loading it on demand.
    pub fn serves_requests(self) -> bool {
        matches!(self, Self::Unloaded | Self::Loading | Self::Running)
    }
}

/// Pure: the Server row's state. `installed` and `alive` are the disk and process facts the
/// caller read (`is_fully_installed`, `is_child_running`), so this stays testable.
pub(super) fn local_server_state(m: &ManagerState, installed: bool, alive: bool) -> LocalServerState {
    match m.child_pid {
        Some(_) if m.server_starting => LocalServerState::Loading,
        Some(_) if alive => LocalServerState::Running,
        // Died on its own after it was ready: the next request loads it again (`acquire`).
        _ if !installed || m.download_in_progress => LocalServerState::NotInstalled,
        _ if m.start_failed => LocalServerState::Failed,
        _ if m.manually_stopped || m.provider != "local" => LocalServerState::Stopped,
        _ => LocalServerState::Unloaded,
    }
}

/// [`local_server_state`] over the live facts. Takes the state already locked.
pub(super) fn current_server_state(m: &ManagerState) -> LocalServerState {
    let alive = m.child_pid.is_some_and(is_child_running);
    local_server_state(m, is_fully_installed(m), alive)
}

/// Seconds until the idle unload, or `None` when none is coming: the setting is off, a request
/// is in flight, or the server isn't loaded.
pub(super) fn unloads_in(m: &ManagerState, state: LocalServerState, now: Instant) -> Option<Duration> {
    (state == LocalServerState::Running && m.unload_when_idle && m.leases == 0)
        .then(|| (m.last_used + IDLE_UNLOAD_AFTER).saturating_duration_since(now))
}

/// Held by one AI request for as long as it uses the local server. Dropping it ends the use
/// and restarts the idle clock.
pub(super) struct LocalLease {
    manager: ManagerLock,
}

impl Drop for LocalLease {
    fn drop(&mut self) {
        let mut guard = self.manager.lock_ignore_poison();
        if let Some(m) = guard.as_mut() {
            m.leases = m.leases.saturating_sub(1);
            m.last_used = Instant::now();
            m.changes.send_replace(());
        }
    }
}

/// Starts the server inside the lock (`server::begin_start` in production). On `Ok` the server is
/// tracked and `server_starting` is set; its health check ends by bumping `changes`.
pub(super) type StartFn = fn(&mut ManagerState) -> Result<(), LocalAiError>;

/// What a request does next, decided under the lock.
#[derive(Debug, PartialEq, Eq)]
enum Step {
    Use(u16),
    Wait,
    Start,
    Refuse(LocalServerState),
}

fn next_step(m: &ManagerState, state: LocalServerState) -> Step {
    match state {
        LocalServerState::Running => m.state.port.map_or(Step::Wait, Step::Use),
        LocalServerState::Loading => Step::Wait,
        LocalServerState::Unloaded => Step::Start,
        other => Step::Refuse(other),
    }
}

/// [`acquire_in`] on the app's `MANAGER`, starting the real server.
pub(super) async fn acquire() -> Result<(LocalLease, u16), AiError> {
    acquire_in(&super::state::MANAGER, super::server::begin_start).await
}

/// Waits until the local server answers and leases it, loading it first when it's unloaded.
/// Returns the lease and the port to send to.
///
/// Concurrent callers share one start: the first one to find it unloaded starts it, and every
/// other caller (and that one) waits on `changes` until the start ends. Dropping the future
/// cancels only the wait; the start runs on for whoever comes next. The wait is bounded by the
/// health check's own 60 s limit, after which the state reads `Failed`.
pub(super) async fn acquire_in(manager: ManagerLock, start: StartFn) -> Result<(LocalLease, u16), AiError> {
    loop {
        let mut changes = {
            let mut guard = manager.lock_ignore_poison();
            let Some(m) = guard.as_mut() else {
                return Err(AiError::Unavailable);
            };
            let state = current_server_state(m);
            match next_step(m, state) {
                Step::Use(port) => {
                    m.leases += 1;
                    m.changes.send_replace(());
                    return Ok((LocalLease { manager }, port));
                }
                Step::Refuse(state) => {
                    log::debug!("AI: the local model isn't available to load ({state:?})");
                    return Err(AiError::Unavailable);
                }
                Step::Start => {
                    if m.child_pid.is_some() {
                        // Already exited and reaped (`is_child_running`): forget it, never signal a
                        // pid the system may have handed to another process since.
                        log::info!("AI: the local model's server stopped on its own, loading it again");
                        forget_exited_server(m);
                    }
                    log::info!("AI: loading the local model for a request");
                    if let Err(e) = start(m) {
                        return Err(match e {
                            LocalAiError::Managed { refusal } => AiError::Managed(refusal),
                            _ => AiError::Unavailable,
                        });
                    }
                }
                Step::Wait => {}
            }
            m.changes.subscribe()
        };
        // A start ends ready, failed, or stopped, and each bumps `changes`; so does any lease, which
        // only costs another look. A closed channel means the manager was replaced.
        if changes.changed().await.is_err() {
            return Err(AiError::Unavailable);
        }
    }
}

/// What the idle watcher does next.
#[derive(Debug, PartialEq, Eq)]
pub(super) enum IdleStep {
    /// The server it watched is gone or replaced; the replacement has its own watcher.
    Exit,
    /// Nothing to time: the setting is off, or a request holds a lease. Wait for a change.
    Hold,
    /// Unload at this moment unless something changes first.
    WaitUntil(Instant),
    /// Idle long enough: unload now.
    Unload,
}

/// Pure: the idle decision for the server with `pid`, at `now`.
pub(super) fn idle_step(m: &ManagerState, pid: u32, now: Instant) -> IdleStep {
    if m.child_pid != Some(pid) || m.server_starting {
        return IdleStep::Exit;
    }
    if !m.unload_when_idle || m.leases > 0 {
        return IdleStep::Hold;
    }
    let deadline = m.last_used + IDLE_UNLOAD_AFTER;
    if now >= deadline {
        IdleStep::Unload
    } else {
        IdleStep::WaitUntil(deadline)
    }
}

/// Watches the ready server with `pid` and unloads it once it's been idle for
/// [`IDLE_UNLOAD_AFTER`]. Wakes only on its deadline or a change (no polling), and exits when the
/// server stops for any other reason. Spawned once per ready server (`server::record_ready`).
pub(super) async fn watch_idle(manager: ManagerLock, pid: u32) {
    loop {
        let (deadline, mut changes) = {
            let mut guard = manager.lock_ignore_poison();
            let Some(m) = guard.as_mut() else { return };
            match idle_step(m, pid, Instant::now()) {
                IdleStep::Exit => return,
                IdleStep::Unload => {
                    log::info!("AI: unloading the local model after five minutes without use (PID {pid})");
                    stop_server(m);
                    let events = m.events.clone();
                    drop(guard);
                    announce(events.as_ref(), ServerEvent::Down);
                    return;
                }
                IdleStep::Hold => (None, m.changes.subscribe()),
                IdleStep::WaitUntil(deadline) => (Some(deadline), m.changes.subscribe()),
            }
        };
        let changed = match deadline {
            None => changes.changed().await,
            Some(deadline) => tokio::select! {
                () = tokio::time::sleep_until(deadline) => Ok(()),
                changed = changes.changed() => changed,
            },
        };
        if changed.is_err() {
            return;
        }
    }
}

#[cfg(test)]
#[path = "on_demand_test.rs"]
mod tests;
