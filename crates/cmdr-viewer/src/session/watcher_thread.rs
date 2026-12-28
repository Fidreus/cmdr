//! Following a file that changes under a session: the watcher thread, tail mode, and reloading.

use super::super::byte_seek::ByteSeekBackend;
use super::super::encoding::FileEncoding;
use super::super::full_load::FullLoadBackend;
use super::super::host::events::FileChange;
use super::super::line_index::LineIndexBackend;
use super::super::origin::SourceOrigin;
use super::super::session_store::{BackendType, ViewerSession};
use super::super::source::OpenedFile;
#[cfg(not(target_family = "wasm"))]
use super::super::watcher::VIEWER_WATCHER_MANAGER;
use super::super::watcher_event::WatcherEvent;
use super::super::{FULL_LOAD_THRESHOLD, FileViewerBackend, Viewer, ViewerError, worker};
#[cfg(test)]
use super::test_gate;
use cmdr_fs::ignore_poison::IgnorePoison;
use cmdr_fs::log_error::LogError;
use log::debug;
#[cfg(not(target_family = "wasm"))]
use std::path::Path;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
#[cfg(not(target_family = "wasm"))]
use std::time::Duration;

/// A fresh handle and backend for the file as it is now: FullLoad under the
/// threshold, ByteSeek above it. A fresh handle, not the session's: a file replaced
/// under the session (an atomic save, a log rotation) is a different file.
fn reopen_backend(
    origin: &SourceOrigin,
    encoding: FileEncoding,
) -> Result<(Box<dyn FileViewerBackend>, BackendType, OpenedFile), ViewerError> {
    let opened = origin.open()?;
    if opened.total_bytes <= FULL_LOAD_THRESHOLD {
        let backend = FullLoadBackend::open_source(&opened, encoding)?;
        Ok((Box::new(backend), BackendType::FullLoad, opened))
    } else {
        let backend = ByteSeekBackend::open_source(&opened, encoding)?;
        Ok((Box::new(backend), BackendType::ByteSeek, opened))
    }
}

/// Queue an EOF for the next drain, coalescing with whatever is already there.
///
/// Always keeps the LARGER EOF: the queue means "the file is at least this
/// big", so a later, smaller event must never shrink it. Every queue write
/// goes through here, including the test hook, so the rule has one home.
///
/// Takes the session ref rather than the id because most callers already hold
/// the `SESSIONS` lock; `push_pending_grew` is the id-taking wrapper.
pub(super) fn coalesce_pending_grew(session: &ViewerSession, new_size: u64) {
    let mut q = session.pending_grew.lock_ignore_poison();
    let next = match *q {
        Some(prev) => prev.max(new_size),
        None => new_size,
    };
    *q = Some(next);
}

/// A finished index, grown to the EOF that queued up while it was being built. An EOF it
/// already covers is old news, ❌ never a size to cut it back to.
pub(super) fn grown_to_pending(
    index: LineIndexBackend,
    pending: Option<u64>,
    cancel: &AtomicBool,
) -> Box<dyn FileViewerBackend> {
    let grown = pending
        .filter(|eof| *eof > index.total_bytes())
        .and_then(|eof| index.extend_to(eof, cancel).ok());
    Box::new(grown.unwrap_or(index))
}

impl Viewer {
    /// Toggle tail mode for a session. When enabled, future watcher `Grew` events
    /// trigger an `extend_to` on the active backend so the open viewport
    /// auto-follows newly appended bytes. When disabled, the FE still receives
    /// `viewer:file-changed:<sid>` events and renders its persistent reload toast.
    ///
    /// Only stores the flag; the catch-up check on enable runs on a thread of its own
    /// (`catch_up_on_tail_enable`), because its stat is what a stalled network mount
    /// blocks on, and a command that outlives its timeout leaves the frontend's switch
    /// off while the flag here is on.
    pub fn set_tail_mode(&self, session_id: &str, enabled: bool) -> Result<(), ViewerError> {
        let sessions = self.sessions();
        let session = sessions.get(session_id).ok_or_else(|| ViewerError::SessionNotFound {
            session_id: session_id.to_string(),
        })?;
        session.tail_mode.store(enabled, Ordering::Relaxed);
        debug!(target: "cmdr_viewer::session", "set_tail_mode: session={}, enabled={}", session_id, enabled);

        if enabled {
            let origin = session.origin.clone();
            let session_id = session_id.to_string();
            let viewer = self.clone();
            worker::spawn(move || viewer.catch_up_on_tail_enable(&session_id, &origin));
        }
        Ok(())
    }

    /// If the file grew while tail mode was off, drive the same path a watcher `Grew`
    /// would: the backend extends (or queues mid-upgrade) and the frontend hears `grew`,
    /// which refetches the viewport, so the catch-up shows without waiting for the next
    /// append. A stat that fails or never returns changes nothing.
    fn catch_up_on_tail_enable(&self, session_id: &str, origin: &SourceOrigin) {
        #[cfg(test)]
        test_gate::TAIL_CATCH_UP.wait_if_armed();
        let Ok(on_disk) = origin.current_size() else {
            return;
        };
        let covered = {
            let sessions = self.sessions();
            let Some(session) = sessions.get(session_id) else {
                return; // closed while the stat ran
            };
            session.backend.load_full().total_bytes()
        };
        if on_disk > covered {
            self.handle_watcher_event(session_id, WatcherEvent::Grew(on_disk));
        }
    }

    /// Reopen the active backend from scratch with the session's current encoding.
    /// Called by the FE's reload toast or by the watcher's rotation handler.
    /// Choice of backend mirrors `open_session`: FullLoad under the threshold,
    /// otherwise ByteSeek. An index build or encoding rebuild in flight is called off, not
    /// restarted.
    pub fn reload(&self, session_id: &str) -> Result<(), ViewerError> {
        let origin;
        let encoding;
        {
            let sessions = self.sessions();
            let session = sessions.get(session_id).ok_or_else(|| ViewerError::SessionNotFound {
                session_id: session_id.to_string(),
            })?;
            origin = session.origin.clone();
            encoding = *session.encoding.lock_ignore_poison();
        }

        let (new_backend, new_type, opened) = reopen_backend(&origin, encoding)?;

        let sessions = self.sessions();
        if let Some(session) = sessions.get(session_id) {
            // A scan in flight reads the handle this replaces.
            session.stop_background_scans();
            *session.file.lock_ignore_poison() = Some(opened);
            session.backend.store(Arc::new(new_backend));
            *session.backend_type.lock_ignore_poison() = new_type;
            // Reset the pending grew queue; the fresh backend covers what the queue
            // was reserving for the old one.
            *session.pending_grew.lock_ignore_poison() = None;
        }
        Ok(())
    }

    /// Manager thread spawned once per session. Does the (blocking,
    /// `fseventsd`-bound) FSEvents subscribe itself — off `open_session`'s critical
    /// path — then owns the resulting `ViewerSubscription` (kept off `ViewerSession`
    /// because the channel receiver isn't `Sync`) and runs the event loop. Drops the
    /// subscription when `stop` flips (set by `close_session`) or when the upstream
    /// channel disconnects; the subscription's `Drop` then unregisters the path from
    /// the shared singleton.
    /// A browser session is never watched: its volume is the page's memory, and a demo
    /// write reaches the viewer on its next open.
    #[cfg(target_family = "wasm")]
    pub(super) fn spawn_watcher_manager(&self, _session_id: String, _path: PathBuf, _stop: Arc<AtomicBool>) {}

    #[cfg(not(target_family = "wasm"))]
    pub(super) fn spawn_watcher_manager(&self, session_id: String, path: PathBuf, stop: Arc<AtomicBool>) {
        let viewer = self.clone();
        worker::spawn(move || {
            // `close_session` may have run before this thread got scheduled; skip
            // the blocking subscribe entirely in that case (nothing registered yet,
            // so nothing to unregister).
            if stop.load(Ordering::Relaxed) {
                return;
            }

            let sub = match VIEWER_WATCHER_MANAGER.subscribe(&path) {
                Ok(sub) => sub,
                Err(e) => {
                    debug!(
                        target: "cmdr_viewer::session",
                        "viewer watcher subscribe failed for {}: {}",
                        cmdr_fs::log_private::LogPrivate::file_path(&path),
                        e
                    );
                    return;
                }
            };

            // `stop` may have flipped while we were subscribing. Returning here
            // drops `sub`, which unregisters the path.
            if stop.load(Ordering::Relaxed) {
                return;
            }

            viewer.catch_up_after_subscribe(&session_id, &path);

            // Poll with a timeout so we periodically check `stop` even if the
            // file's idle: this is the only way the manager exits when
            // `close_session` runs without the file changing first.
            const POLL: Duration = Duration::from_millis(200);
            loop {
                if stop.load(Ordering::Relaxed) {
                    return;
                }
                if let Some(event) = sub.recv_timeout(POLL) {
                    if stop.load(Ordering::Relaxed) {
                        return;
                    }
                    viewer.handle_watcher_event(&session_id, event);
                }
            }
        });
    }

    /// Closes the open→subscribe missed-append window. Because the subscribe runs
    /// in the background and blocks for an unbounded time, an append can land
    /// between open and the watcher going live — and the watcher's size baseline is
    /// the on-disk EOF *at subscribe time*, so that append would fire no event and
    /// stay invisible. We compare the current on-disk size against what the active
    /// backend covers and, if the file grew, drive the same path a real `Grew`
    /// event would. Comparing against live backend coverage (rather than a captured
    /// open-time EOF) makes this correct regardless of whether the ByteSeek →
    /// LineIndex upgrade has already stored: mid-upgrade it queues into
    /// `pending_grew` (drained by the swap), post-upgrade it tail-extends or emits.
    #[cfg(not(target_family = "wasm"))]
    fn catch_up_after_subscribe(&self, session_id: &str, path: &Path) {
        let Ok(meta) = std::fs::metadata(path) else {
            return;
        };
        let on_disk = meta.len();
        let covered = {
            let sessions = self.sessions();
            let Some(session) = sessions.get(session_id) else {
                return; // session closed while we were subscribing
            };
            session.backend.load_full().total_bytes()
        };
        if on_disk > covered {
            self.handle_watcher_event(session_id, WatcherEvent::Grew(on_disk));
        }
    }

    /// What session `session_id` does when its volume's reader finds the file changed
    /// under it (`volume_source::ReplacementHook`: SMB refusing to splice two versions
    /// after a reconnect): what a watcher seeing the file replaced does, on a job of its
    /// own so the read that found it returns first. Holds the viewer weakly, since the
    /// hook lives inside a session the viewer holds.
    pub(super) fn reload_on_replacement(&self, session_id: &str) -> impl Fn() + Send + Sync + 'static {
        let viewer = Arc::downgrade(&self.0);
        let session_id = session_id.to_string();
        move || {
            let Some(state) = viewer.upgrade() else {
                return;
            };
            let viewer = Viewer(state);
            let session_id = session_id.clone();
            drop(worker::spawn(move || {
                viewer.handle_watcher_event(&session_id, WatcherEvent::Replaced);
            }));
        }
    }

    fn emit_file_changed(&self, session_id: &str, change: FileChange) {
        self.host().events.file_changed(session_id, change);
    }

    fn handle_watcher_event(&self, session_id: &str, event: WatcherEvent) {
        match event {
            WatcherEvent::MetadataOnly => {
                // No bytes changed; nothing for the viewer to do.
            }
            WatcherEvent::Grew(new_size) => {
                // Always tell the FE.
                self.emit_file_changed(session_id, FileChange::Grew { new_size });

                // Look up session state to decide whether to queue or apply.
                let (queue, can_extend, is_tail) = {
                    let sessions = self.sessions();
                    let Some(session) = sessions.get(session_id) else {
                        return;
                    };
                    let upgrading = session.upgrading.lock_ignore_poison().is_some();
                    let rebuilding = session.rebuilding.lock_ignore_poison().is_some();
                    (
                        upgrading || rebuilding,
                        !upgrading && !rebuilding,
                        session.tail_mode.load(Ordering::Relaxed),
                    )
                };

                if queue {
                    self.push_pending_grew(session_id, new_size);
                    return;
                }
                if can_extend && is_tail {
                    self.apply_tail_extend(session_id, new_size);
                }
            }
            WatcherEvent::Shrunk | WatcherEvent::Replaced => {
                self.emit_file_changed(session_id, FileChange::Rotated);
                // Best-effort reload; failure here surfaces on the next FE
                // interaction.
                let _ = self.reload(session_id);
            }
        }
    }

    /// Apply a single tail-mode extension under the drain-and-swap-under-lock
    /// protocol.
    ///
    /// Race protocol: `extend_to_boxed` can take seconds for a multi-MB append, so
    /// we run it OUTSIDE the SESSIONS lock. That opens a window in which an
    /// encoding rebuild or upgrade can install a fresh backend via
    /// `ArcSwap::store`. Snapshotting the backend `Arc` before the long extend and
    /// re-comparing via `Arc::ptr_eq` after — under the SESSIONS lock — lets us
    /// detect that case and discard the stale extend instead of clobbering the
    /// fresh backend. The new EOF is re-queued into `pending_grew` so the rebuild
    /// swap or a follow-up watcher event still catches up.
    ///
    /// FullLoad can't extend in place, so it reopens instead, through the same
    /// snapshot-and-compare: still FullLoad while the file fits, ByteSeek once it
    /// crosses the threshold. Without this, tail mode does nothing under 1 MB.
    fn apply_tail_extend(&self, session_id: &str, new_size: u64) {
        let dummy_cancel = AtomicBool::new(false);

        let (backend_snapshot, reopen_from) = {
            let sessions = self.sessions();
            let Some(session) = sessions.get(session_id) else {
                return;
            };
            // Re-check: an upgrade or rebuild may have started between the watcher
            // thread's read and this lock acquisition. Queue and bail in that case.
            if session.upgrading.lock_ignore_poison().is_some() || session.rebuilding.lock_ignore_poison().is_some() {
                coalesce_pending_grew(session, new_size);
                return;
            }
            let backend = session.backend.load_full();
            if new_size <= backend.total_bytes() {
                return;
            }
            let reopen_from = matches!(*session.backend_type.lock_ignore_poison(), BackendType::FullLoad)
                .then(|| (session.origin.clone(), *session.encoding.lock_ignore_poison()));
            (backend, reopen_from)
        };

        let (extended, new_type, reopened) = match reopen_from {
            Some((origin, encoding)) => match reopen_backend(&origin, encoding) {
                Ok((backend, backend_type, opened)) => (backend, Some(backend_type), Some(opened)),
                Err(e) => {
                    debug!(
                        target: "cmdr_viewer::session",
                        "apply_tail_extend: reopening session {session_id} failed: {e}",
                        e = LogError(&e)
                    );
                    return;
                }
            },
            None => match backend_snapshot.extend_to_boxed(new_size, &dummy_cancel) {
                Ok(b) => (b, None, None),
                Err(e) => {
                    debug!(
                        target: "cmdr_viewer::session",
                        "apply_tail_extend: extending session {session_id} failed: {e}",
                        e = LogError(&e)
                    );
                    return;
                }
            },
        };

        // Re-acquire the lock and verify the backend we extended is still the one
        // installed. If an encoding rebuild or upgrade swapped a new backend in
        // during our extend, our extended-from-stale backend would clobber it.
        let sessions = self.sessions();
        let Some(session) = sessions.get(session_id) else {
            return;
        };
        let current = session.backend.load_full();
        if Arc::ptr_eq(&current, &backend_snapshot) {
            session.backend.store(Arc::new(extended));
            if let Some(new_type) = new_type {
                *session.backend_type.lock_ignore_poison() = new_type;
            }
            if let Some(opened) = reopened {
                *session.file.lock_ignore_poison() = Some(opened);
            }
        } else {
            // A fresh backend was installed during our extend. Discard the stale
            // extend and re-queue the EOF so the rebuild's drain-and-swap (or a
            // follow-up watcher event) picks it up. The new backend may already
            // cover `new_size` via its own drain; in that case the queue is
            // harmlessly higher than `total_bytes` and the next pass treats it as
            // a no-op.
            debug!(
                target: "cmdr_viewer::session",
                "apply_tail_extend: backend changed during extend; discarding stale extend for session {}",
                session_id
            );
            coalesce_pending_grew(session, new_size);
        }
    }

    pub(super) fn push_pending_grew(&self, session_id: &str, new_size: u64) {
        let sessions = self.sessions();
        if let Some(session) = sessions.get(session_id) {
            coalesce_pending_grew(session, new_size);
        }
    }
}
