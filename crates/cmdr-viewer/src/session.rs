//! ViewerSession: orchestrates file viewer backends and manages session lifecycle.
//!
//! Opens a file, picks the right backend based on file size, and provides a session-based
//! API for the frontend. Sessions are cached by ID and cleaned up on close.
//!
//! Here: the window links, the reads, and the teardown. Opening, searching, saving, switching
//! encodings, and following a changing file each have a file under `session/`.

use super::Viewer;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use cmdr_fs::ignore_poison::IgnorePoison;
use log::debug;
use serde::Serialize;

use super::range_read::{RangeEnd, read_range as do_read_range};
use super::session_store::BackendType;
use super::{FileViewerBackend, LineChunk, SeekTarget, TotalRows, ViewerError};

mod encoding_switch;
mod open;
mod save;
mod search;
mod watcher_thread;

pub use encoding_switch::{EncodingChoice, EncodingOptions};
pub use save::{SaveProgress, SavedAs};
pub use search::SearchPollResult;
pub(super) use search::finalize_search_status;
#[cfg(not(target_family = "wasm"))]
pub(super) use search::run_search_watchdog;
#[cfg(test)]
pub(super) use search::{SEARCH_WATCHDOG_BUDGET, SEARCH_WATCHDOG_POLL};

/// Current status of a viewer session.
#[derive(Debug, Clone, Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct ViewerSessionStatus {
    pub backend_type: BackendType,
    pub is_indexing: bool,
    /// How many ROWS the file has, and whether that is a count or an estimate. The
    /// frontend's scroll coordinate, so the poll that watches the index build is what
    /// swaps `ByteSeekBackend`'s estimate for `LineIndexBackend`'s real count.
    pub total_rows: TotalRows,
    /// Physical lines, if the backend knows them. The gutter's numbering and the
    /// status bar's count, ❌ never a row coordinate.
    pub total_lines: Option<usize>,
}

impl Viewer {
    /// Records the window-label → session-id link (`Viewer`'s window map says why).
    /// Called from `viewer_open` with the opening window's label. A label with no session
    /// (empty string) is ignored.
    pub fn register_window_session(&self, window_label: &str, session_id: &str) {
        if window_label.is_empty() {
            return;
        }
        self.windows().insert(window_label.to_string(), session_id.to_string());
    }

    /// Frees the session owned by `window_label`, if any. Called from the window
    /// `Destroyed`/`CloseRequested` handler for `viewer-*` windows. Idempotent: a
    /// window with no recorded session (or an already-closed session) is a no-op.
    pub fn close_session_for_window(&self, window_label: &str) {
        // A window closed mid-pull has no session yet: stop the pull instead. Abandon
        // BEFORE reading the link, so an open that delivers in between has recorded it.
        self.abandon_pending_open_for_window(window_label);
        let session_id = self.windows().remove(window_label);
        if let Some(session_id) = session_id {
            // Reuse the normal teardown; ignore SessionNotFound (the FE may have
            // already closed it via `viewer_close`).
            let _ = self.close_session(&session_id);
        }
    }
}

/// Whether this host scans a whole file in the background: the ByteSeek → LineIndex
/// upgrade and the LineIndex rebuild after an encoding switch. Not in the browser, where a
/// job runs inline (`worker.rs`) and a whole-file scan would freeze the page; a session
/// there stays on ByteSeek with its estimated row count.
const BACKGROUND_SCANS: bool = cfg!(not(target_family = "wasm"));

impl Viewer {
    /// Gets the current status of a session (backend type, indexing state).
    pub fn get_session_status(&self, session_id: &str) -> Result<ViewerSessionStatus, ViewerError> {
        let sessions = self.sessions();
        let session = sessions.get(session_id).ok_or_else(|| ViewerError::SessionNotFound {
            session_id: session_id.to_string(),
        })?;
        let backend = session.load_backend();
        let is_indexing =
            session.upgrading.lock_ignore_poison().is_some() || session.rebuilding.lock_ignore_poison().is_some();

        Ok(ViewerSessionStatus {
            backend_type: session.backend_type.lock_ignore_poison().clone(),
            is_indexing,
            total_rows: backend.total_rows(),
            total_lines: backend.total_lines(),
        })
    }

    /// Gets a range of lines from a session. `cancel` is the fetch's own flag (see
    /// [`FileViewerBackend::get_lines`]).
    pub fn get_lines(
        &self,
        session_id: &str,
        target: SeekTarget,
        count: usize,
        cancel: &AtomicBool,
    ) -> Result<LineChunk, ViewerError> {
        let (backend, backend_type) = {
            let sessions = self.sessions();
            let session = sessions.get(session_id).ok_or_else(|| ViewerError::SessionNotFound {
                session_id: session_id.to_string(),
            })?;
            (
                session.load_backend(),
                session.backend_type.lock_ignore_poison().clone(),
            )
        };

        debug!(
            "get_lines: session={}, backend_type={:?}, target={:?}, count={}",
            session_id,
            backend_type,
            // allowed-log-private: a seek target (a row or byte), not a path
            target,
            count
        );

        backend.get_lines(&target, count, cancel)
    }

    /// Reads a bounded slice of the session's original bytes, without text decoding.
    /// The session's handle reads the shared temp for routed and device files.
    pub fn get_bytes(&self, session_id: &str, offset: u64, count: usize) -> Result<Vec<u8>, ViewerError> {
        const MAX_BYTES: usize = 64 * 1024;
        let file = {
            let sessions = self.sessions();
            let session = sessions.get(session_id).ok_or_else(|| ViewerError::SessionNotFound {
                session_id: session_id.to_string(),
            })?;
            session.file_at_backend_size()?
        };
        let wanted = file.total_bytes.saturating_sub(offset).min(count.min(MAX_BYTES) as u64) as usize;
        let mut bytes = vec![0u8; wanted];
        let read = file.source.read_at(offset, &mut bytes)?;
        bytes.truncate(read);
        Ok(bytes)
    }
}

impl Viewer {
    /// Reads a logical range of the file as a single UTF-8 string.
    ///
    /// `read_id` is caller-provided so the FE can call `cancel_read(session_id, read_id)`
    /// from a separate gesture (Escape) without an extra round-trip to learn the id. The id
    /// only has to be unique within the session's active reads; the FE uses a monotonic
    /// counter.
    ///
    /// The whole range lands in memory here, which is why the copy dialogs cap what the
    /// clipboard path will read; `write_range_to_file` streams instead. Locking and
    /// cancellation plumbing: [`Self::with_registered_read`].
    pub fn read_range(
        &self,
        session_id: &str,
        read_id: u64,
        anchor: RangeEnd,
        focus: RangeEnd,
    ) -> Result<String, ViewerError> {
        self.with_registered_read(session_id, read_id, |backend, cancel| {
            do_read_range(backend, anchor, focus, cancel)
        })
    }

    /// Runs `body` against the session's backend with `read_id` registered in
    /// `active_reads`, so `cancel_read` (or session close) can stop it, and unregisters it
    /// afterwards whether the read succeeded, failed, or was cancelled.
    ///
    /// Holds the global SESSIONS lock only long enough to clone the backend `Arc` and
    /// register the flag; `body` runs outside it, so other commands (`cancel_read`,
    /// `get_session_status`, line fetches) stay responsive while a large read is in flight.
    fn with_registered_read<T>(
        &self,
        session_id: &str,
        read_id: u64,
        body: impl FnOnce(&dyn FileViewerBackend, &AtomicBool) -> Result<T, ViewerError>,
    ) -> Result<T, ViewerError> {
        let (backend, cancel_flag) = {
            let sessions = self.sessions();
            let session = sessions.get(session_id).ok_or_else(|| ViewerError::SessionNotFound {
                session_id: session_id.to_string(),
            })?;
            let flag = Arc::new(AtomicBool::new(false));
            session.active_reads.lock_ignore_poison().insert(read_id, flag.clone());
            (session.load_backend(), flag)
        };

        let result = body(backend.as_ref().as_ref(), &cancel_flag);

        if let Some(sessions) = self.sessions_if_healthy()
            && let Some(session) = sessions.get(session_id)
        {
            session.active_reads.lock_ignore_poison().remove(&read_id);
        }

        result
    }
}

impl Viewer {
    /// Flips the cancel flag for an in-flight read. No-op if the read has already finished
    /// (the entry was removed from `active_reads` when the read returned).
    pub fn cancel_read(&self, session_id: &str, read_id: u64) -> Result<(), ViewerError> {
        let sessions = self.sessions();
        let session = sessions.get(session_id).ok_or_else(|| ViewerError::SessionNotFound {
            session_id: session_id.to_string(),
        })?;
        if let Some(flag) = session.active_reads.lock_ignore_poison().get(&read_id) {
            flag.store(true, Ordering::Relaxed);
        }
        Ok(())
    }

    /// Closes a viewer session and frees resources.
    pub fn close_session(&self, session_id: &str) -> Result<(), ViewerError> {
        // Drop any window→session mapping pointing at this session so the map
        // doesn't accumulate stale entries when the FE closes via the `viewer_close`
        // IPC (the common in-app close path). The map holds one entry per open
        // viewer window, so the linear scan is cheap.
        self.windows().retain(|_, sid| sid != session_id);
        // A compare window's session is a compare (`compare/`): its sides' temps go with it.
        #[cfg(not(target_family = "wasm"))]
        self.close_compare(session_id);

        let mut sessions = self.sessions();
        if let Some(session) = sessions.remove(session_id) {
            // Cancel any ongoing search
            if let Some(search) = &session.search {
                search.cancel.store(true, Ordering::Relaxed);
            }
            // Cancel any ongoing upgrade
            if let Some(upgrade_cancel) = session.upgrading.lock_ignore_poison().as_ref() {
                upgrade_cancel.store(true, Ordering::Relaxed);
            }
            // Cancel any ongoing encoding rebuild
            if let Some(rebuild_cancel) = session.rebuilding.lock_ignore_poison().as_ref() {
                rebuild_cancel.store(true, Ordering::Relaxed);
            }
            // Stop the watcher manager thread; dropping the Arc<ViewerSubscription>
            // when `session` falls out of scope unregisters the underlying path.
            session.watcher_stop.store(true, Ordering::Relaxed);
            // Cancel any in-flight range reads so they exit promptly with `Cancelled`.
            for flag in session.active_reads.lock_ignore_poison().values() {
                flag.store(true, Ordering::Relaxed);
            }
            // Drop the `cmdr-media://` token (if any) so a closed-window viewer can't
            // leave a live token mapping a real path. This is the single choke point both
            // teardown paths (the `viewer_close` IPC and the `WindowEvent::Destroyed` net
            // via `close_session_for_window`) funnel through.
            if let Some(token) = &session.media_token {
                self.drop_token(token);
            }
            // A Markdown session's image tokens go the same way, and its image pulls stop.
            if let Some(document) = &session.markdown {
                document.close();
            }
            // `session` drops at the end of this block, and with it its share of the
            // preview temp (if any): `PreviewTemp`'s `Drop` removes the subdir once the
            // last session sharing it (a view switch's twin) has closed.
        }
        Ok(())
    }
}

#[cfg(any(test, feature = "testing"))]
pub mod test_hooks;
/// Re-exported so the gate points above and every test keep referring to
/// `session::test_gate` / `session::test_only_*` unqualified.
#[cfg(any(test, feature = "testing"))]
pub use test_hooks::*;
