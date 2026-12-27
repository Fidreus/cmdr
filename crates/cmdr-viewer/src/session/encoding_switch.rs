//! The encodings a session offers, and switching between them, which can rebuild the line index.

use super::super::byte_seek::ByteSeekBackend;
use super::super::encoding::{FileEncoding, same_byte_layout};
use super::super::full_load::FullLoadBackend;
use super::super::line_index::LineIndexBackend;
use super::super::session_store::BackendType;
use super::super::{FileViewerBackend, Viewer, ViewerError, worker};
use super::BACKGROUND_SCANS;
#[cfg(test)]
use super::{RebuildExitGuard, test_gate};
use cmdr_fs::ignore_poison::IgnorePoison;
use log::debug;
use serde::Serialize;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

/// One row in the encoding dropdown.
#[derive(Debug, Clone, Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct EncodingChoice {
    pub encoding: FileEncoding,
    pub label: String,
    pub group: super::super::encoding::EncodingGroup,
}

/// Returned by `viewer_get_encoding_options`: current selection, detected encoding, and
/// the full list of dropdown rows. The FE shows `detected` with a "(Detected)" suffix.
#[derive(Debug, Clone, Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct EncodingOptions {
    pub current: FileEncoding,
    pub detected: FileEncoding,
    pub all: Vec<EncodingChoice>,
}

/// All encodings the viewer offers, in dropdown order (Unicode first, then Western).
fn all_encoding_choices() -> Vec<EncodingChoice> {
    use FileEncoding::*;
    [
        Utf8,
        Utf8WithBom,
        Utf16Le,
        Utf16Be,
        Windows1252,
        Iso8859_1,
        MacRoman,
        UsAscii,
    ]
    .iter()
    .map(|enc| EncodingChoice {
        encoding: *enc,
        label: enc.label().to_string(),
        group: enc.group(),
    })
    .collect()
}

impl Viewer {
    /// Returns the list of selectable encodings plus the currently-active and detected
    /// encoding for this session. The FE renders the dropdown directly from this; no
    /// hard-coded encoding list lives on the FE.
    pub fn get_encoding_options(&self, session_id: &str) -> Result<EncodingOptions, ViewerError> {
        let sessions = self.sessions();
        let session = sessions.get(session_id).ok_or_else(|| ViewerError::SessionNotFound {
            session_id: session_id.to_string(),
        })?;
        Ok(EncodingOptions {
            current: *session.encoding.lock_ignore_poison(),
            detected: session.detected_encoding,
            all: all_encoding_choices(),
        })
    }

    /// Switches the active encoding for an open session.
    ///
    /// Two modes:
    ///
    /// - **Instant** when [`same_byte_layout`] holds: only the decoder changes; the
    ///   newline index stays valid. This is the UTF-8 ↔ Windows-1252 ↔ Mac Roman case.
    ///   The current backend's `encoding` field is read by `get_lines` / `search`, so we
    ///   need to actually swap in a fresh backend with the new encoding — but no
    ///   reindex is needed. ByteSeek and FullLoad just reopen with the new encoding;
    ///   for LineIndex we'd want to keep the index. We approximate this today by
    ///   reopening LineIndex too (cheap relative to the actual file scan because the
    ///   newline scanner is `memchr`-fast for ASCII-compatible encodings). Future
    ///   refactor: stash a new backend with the same checkpoints + new encoding without
    ///   re-scanning.
    /// - **Rebuild** otherwise: swap to a fresh ByteSeek so the viewport stays
    ///   interactive, then spawn a thread that rebuilds the LineIndex (or FullLoad)
    ///   under the new encoding. The thread follows the drain-and-swap-under-lock
    ///   protocol: drain `pending_grew`, optionally `extend_to`, `backend.store`, clear
    ///   `rebuilding`, all inside one `pending_grew` mutex critical section.
    ///
    /// Returns immediately. The FE polls `get_session_status` for `is_indexing` and
    /// switches its progress indicator like for the initial ByteSeek → LineIndex upgrade.
    pub fn set_encoding(&self, session_id: &str, new_encoding: FileEncoding) -> Result<(), ViewerError> {
        let file;
        let was_full_load;
        let current_encoding;
        let prev_cancel: Option<Arc<AtomicBool>>;
        {
            let sessions = self.sessions();
            let session = sessions.get(session_id).ok_or_else(|| ViewerError::SessionNotFound {
                session_id: session_id.to_string(),
            })?;
            file = session.file_at_backend_size()?;
            was_full_load = matches!(*session.backend_type.lock_ignore_poison(), BackendType::FullLoad);
            current_encoding = *session.encoding.lock_ignore_poison();
            // Cancel any in-flight rebuild from a previous set_encoding call. The earlier
            // rebuild observes the flag and exits; the new rebuild owns the swap.
            prev_cancel = session.rebuilding.lock_ignore_poison().clone();
        }
        if current_encoding == new_encoding {
            return Ok(());
        }
        if let Some(cancel) = prev_cancel {
            cancel.store(true, Ordering::Relaxed);
        }

        // FullLoad path: reopen + atomic swap. Fast enough on <1 MB files that no
        // background thread is needed.
        if was_full_load {
            let new_backend: Box<dyn FileViewerBackend> = Box::new(FullLoadBackend::open_source(&file, new_encoding)?);
            let sessions = self.sessions();
            if let Some(session) = sessions.get(session_id) {
                session.backend.store(Arc::new(new_backend));
                *session.encoding.lock_ignore_poison() = new_encoding;
            }
            return Ok(());
        }

        // Instant-swap path: when the byte layout is identical (same BOM + both
        // ASCII-newline-compatible), the existing LineIndex / ByteSeek is still
        // valid. We swap only the encoding field via `with_encoding`. No
        // background rebuild; the viewport stays unchanged except per-line decode.
        if same_byte_layout(current_encoding, new_encoding) {
            debug!(
                target: "cmdr_viewer::session",
                "set_encoding: instant swap {:?} -> {:?} (same byte layout)",
                current_encoding, new_encoding
            );
            let sessions = self.sessions();
            if let Some(session) = sessions.get(session_id) {
                let backend = session.backend.load_full();
                if let Some(swapped) = backend.with_encoding(new_encoding) {
                    session.backend.store(Arc::new(swapped));
                    *session.encoding.lock_ignore_poison() = new_encoding;
                    return Ok(());
                }
                // Backend declined the instant swap (e.g. FullLoad pre-decoded
                // its lines). Fall through to the rebuild path.
            }
        }

        // Large-file path: snap to ByteSeek immediately so the viewport stays interactive,
        // then rebuild LineIndex under the new encoding in the background.
        let bs = ByteSeekBackend::open_source(&file, new_encoding)?;
        let bs_box: Box<dyn FileViewerBackend> = Box::new(bs);
        let cancel = Arc::new(AtomicBool::new(false));
        {
            let sessions = self.sessions();
            if let Some(session) = sessions.get(session_id) {
                session.backend.store(Arc::new(bs_box));
                *session.backend_type.lock_ignore_poison() = BackendType::ByteSeek;
                *session.encoding.lock_ignore_poison() = new_encoding;
                *session.rebuilding.lock_ignore_poison() = BACKGROUND_SCANS.then(|| cancel.clone());
            }
        }
        if !BACKGROUND_SCANS {
            return Ok(());
        }

        let session_id_clone = session_id.to_string();
        let cancel_for_thread = cancel.clone();
        let viewer = self.clone();
        worker::spawn(move || {
            #[cfg(test)]
            let _exit_guard = RebuildExitGuard;
            #[cfg(test)]
            test_gate::REBUILD_PRE_SCAN.wait_if_armed();
            match LineIndexBackend::open_source(&file, new_encoding, &cancel_for_thread) {
                Ok(new_backend) => {
                    // See the upgrade thread: parks with the scan done, before the
                    // drain-and-swap. Holds no lock.
                    #[cfg(test)]
                    test_gate::REBUILD_PRE_DRAIN.wait_if_armed();
                    if cancel_for_thread.load(Ordering::Relaxed) {
                        return;
                    }
                    let sessions = viewer.sessions();
                    if let Some(session) = sessions.get(&session_id_clone) {
                        // Make sure we're still the owning rebuild before swapping.
                        let still_owner = session
                            .rebuilding
                            .lock_ignore_poison()
                            .as_ref()
                            .map(|c| Arc::ptr_eq(c, &cancel_for_thread))
                            .unwrap_or(false);
                        if !still_owner {
                            return;
                        }
                        // Drain-and-swap critical section.
                        let mut pending_lock = session.pending_grew.lock_ignore_poison();
                        let pending = pending_lock.take();
                        let final_backend: Box<dyn FileViewerBackend> = match pending {
                            Some(eof) if eof > new_backend.total_bytes() => {
                                match new_backend.extend_to(eof, &cancel_for_thread) {
                                    Ok(extended) => Box::new(extended),
                                    Err(_) => Box::new(new_backend),
                                }
                            }
                            _ => Box::new(new_backend),
                        };
                        session.backend.store(Arc::new(final_backend));
                        #[cfg(test)]
                        test_gate::note_rebuild_store();
                        *session.backend_type.lock_ignore_poison() = BackendType::LineIndex;
                        *session.rebuilding.lock_ignore_poison() = None;
                        drop(pending_lock);
                    }
                }
                Err(_) => {
                    let sessions = viewer.sessions();
                    if let Some(session) = sessions.get(&session_id_clone) {
                        let still_owner = session
                            .rebuilding
                            .lock_ignore_poison()
                            .as_ref()
                            .map(|c| Arc::ptr_eq(c, &cancel_for_thread))
                            .unwrap_or(false);
                        if still_owner {
                            *session.rebuilding.lock_ignore_poison() = None;
                        }
                    }
                }
            }
        });

        Ok(())
    }
}
