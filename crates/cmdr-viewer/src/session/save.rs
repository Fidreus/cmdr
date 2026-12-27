//! Saving a range of a session to a file: the chunked write, its progress, and what form it landed in.

use super::super::encoding::FileEncoding;
use super::super::range_read::{
    RangeEnd, RawSource, RowForm, STREAM_CHUNK_BYTES, Walked, read_range_streamed as stream_range,
};
use super::super::source::OpenedFile;
use super::super::{Viewer, ViewerError};
use cmdr_fs::ignore_poison::IgnorePoison;
use serde::Serialize;
use std::io::Write;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
/// What a save reports while it runs, so a watcher can tell "slow" from "stopped".
///
/// A save has no honest upper bound on how long it may take (it's the way out of the
/// clipboard's size refusal, and the selection can be any size), so the IPC layer
/// watches it for silence rather than for elapsed time: it reads `bytes_written` on a
/// timer, and the count moving is the save's sign of life. See
/// `commands/file_viewer.rs` § `SAVE_STALL_LIMIT`.
#[derive(Debug, Default)]
pub struct SaveProgress {
    bytes_written: std::sync::atomic::AtomicU64,
    done: AtomicBool,
}

impl SaveProgress {
    pub fn new() -> Self {
        Self::default()
    }

    /// Bytes handed to the destination so far.
    pub fn bytes_written(&self) -> u64 {
        self.bytes_written.load(Ordering::Relaxed)
    }

    /// True once the save has returned, whatever its outcome. A watcher about to give
    /// up on a silent save checks this first: the last chunk of a big save can take
    /// longer than the stall limit, and the silence that follows it is the save
    /// finishing, not stalling.
    pub fn is_done(&self) -> bool {
        self.done.load(Ordering::Relaxed)
    }

    fn note_written(&self, bytes: usize) {
        self.bytes_written.fetch_add(bytes as u64, Ordering::Relaxed);
    }

    fn note_done(&self) {
        self.done.store(true, Ordering::Relaxed);
    }
}

/// What a finished save wrote, so the viewer can say so when it isn't the UTF-8 text
/// the user would expect.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, specta::Type)]
#[serde(tag = "kind", rename_all = "camelCase", rename_all_fields = "camelCase")]
pub enum SavedAs {
    /// UTF-8 text: the range decoded cleanly, or the source is UTF-8 and the bytes its
    /// decode couldn't read are kept as they are.
    Utf8,
    /// The source's own bytes, in its own encoding (plus its BOM), because some
    /// characters in the range couldn't be decoded and UTF-8 would have replaced them.
    SourceEncoding { encoding: FileEncoding },
}

/// Where a save reads the source's own bytes from, opened only if a row asks: a save
/// whose decode is clean never does.
struct SaveSource<'a> {
    viewer: &'a Viewer,
    session_id: String,
    encoding: FileEncoding,
    opened: std::cell::OnceCell<Result<OpenedFile, ViewerError>>,
}

impl<'a> SaveSource<'a> {
    fn of(viewer: &'a Viewer, session_id: &str) -> Result<Self, ViewerError> {
        let sessions = viewer.sessions();
        let session = sessions.get(session_id).ok_or_else(|| ViewerError::SessionNotFound {
            session_id: session_id.to_string(),
        })?;
        Ok(Self {
            viewer,
            session_id: session_id.to_string(),
            encoding: *session.encoding.lock_ignore_poison(),
            opened: std::cell::OnceCell::new(),
        })
    }

    /// The source's bytes in `[start, end)`.
    fn read(&self, start: u64, end: u64) -> Result<Vec<u8>, ViewerError> {
        let opened = self.opened.get_or_init(|| {
            let sessions = self.viewer.sessions();
            let session = sessions
                .get(&self.session_id)
                .ok_or_else(|| ViewerError::SessionNotFound {
                    session_id: self.session_id.clone(),
                })?;
            session.file_at_backend_size()
        });
        let file = opened.as_ref().map_err(Clone::clone)?;
        let len = usize::try_from(end.saturating_sub(start)).map_err(|_| ViewerError::OutOfRange)?;
        let mut bytes = vec![0u8; len];
        let mut filled = 0;
        while filled < len {
            let read = file.source.read_at(start + filled as u64, &mut bytes[filled..])?;
            if read == 0 {
                break;
            }
            filled += read;
        }
        bytes.truncate(filled);
        Ok(bytes)
    }
}

impl Viewer {
    /// Streams a range to `dest_path`, decoded to UTF-8 and written atomically. Uses the
    /// same `read_id` cancellation plumbing as `read_range`. Write is temp+rename for
    /// crash-safety: if the process dies mid-write, the user keeps their original file (if
    /// any) instead of a half-written one.
    ///
    /// Memory is one [`STREAM_CHUNK_BYTES`] buffer, not one range: this is the way out the
    /// copy dialog offers when the clipboard refuses a selection for being too big, so
    /// reading the range into a `String` here would allocate exactly what the refusal is
    /// protecting the user from.
    ///
    /// The bytes go through the same decode as an on-screen read, so a UTF-16 (or any
    /// other non-UTF-8) source saves as UTF-8 text. Chunks break on line boundaries, so no
    /// character is ever split across two writes. Where the selection holds a character
    /// the decode lost (U+FFFD for bytes it couldn't read), the save keeps the source's
    /// bytes instead: a UTF-8 source writes them in place, so a stray Latin-1 or binary
    /// byte past the detection head reaches the copy unchanged; any other source starts
    /// over and writes the whole range in its own encoding, answering
    /// [`SavedAs::SourceEncoding`]. `DETAILS.md` § "A save keeps bytes the decode lost".
    ///
    /// On success, returns how the range was written. On `Cancelled`, and on any other error, the partial
    /// temp file is best-effort removed and the typed error is returned, so a stopped save
    /// leaves nothing behind. The cancel flag is read once more right before the rename:
    /// a stall watch that gave up (and said so) while the last write hung must not see the
    /// destination change after its answer.
    ///
    /// Reports each write into `progress`, and marks it done on every exit: that's what
    /// lets the IPC layer watch a save for silence instead of holding it to a total
    /// deadline it has no honest way to meet.
    pub fn write_range_to_file(
        &self,
        session_id: &str,
        read_id: u64,
        anchor: RangeEnd,
        focus: RangeEnd,
        dest_path: &Path,
        progress: &SaveProgress,
    ) -> Result<SavedAs, ViewerError> {
        let result = self.write_range_to_file_inner(session_id, read_id, anchor, focus, dest_path, progress);
        progress.note_done();
        result
    }

    fn write_range_to_file_inner(
        &self,
        session_id: &str,
        read_id: u64,
        anchor: RangeEnd,
        focus: RangeEnd,
        dest_path: &Path,
        progress: &SaveProgress,
    ) -> Result<SavedAs, ViewerError> {
        // Atomic write: write to a `<dest>.cmdr-tmp-<uuid>` sibling, then rename. The
        // same-FS rename gives us atomicity on local volumes (and is best-effort
        // elsewhere). The house mint names it, so a name at the filesystem's limit
        // still gets a temp that fits, and the pane hides it while it's written.
        let staged = cmdr_fs::staging::StagingTemp::mint(dest_path, None);
        let tmp_path = staged.path();

        let source = SaveSource::of(self, session_id)?;
        let read = |start: u64, end: u64| source.read(start, end);
        let raw = RawSource {
            read: &read,
            encoding: source.encoding,
        };

        let landed = self.with_registered_read(session_id, read_id, |backend, cancel| {
            // Text first, watching for lost characters. A walk that meets one in a
            // non-UTF-8 source starts over writing the source's own bytes, and one whose
            // source bytes stopped matching its rows starts over as plain text: at most
            // three walks, each streamed, so memory stays one chunk.
            let mut form = RowForm::TextKeepingLoss(raw);
            let saved = loop {
                // Unbuffered on purpose: each piece the reader hands over is already a
                // chunk, so a `BufWriter` would only copy it a second time. `create`
                // truncates, so a walk that starts over starts on an empty temp.
                let mut file = std::fs::File::create(tmp_path)?;
                if let RowForm::Source(_) = form {
                    // The rows start past the BOM; without it, a UTF-16 copy reads as noise.
                    file.write_all(source.encoding.bom_bytes())?;
                }
                let mut sink = |piece: &[u8]| {
                    file.write_all(piece)?;
                    progress.note_written(piece.len());
                    Ok(())
                };
                let walked = stream_range(
                    backend,
                    anchor.clone(),
                    focus.clone(),
                    cancel,
                    STREAM_CHUNK_BYTES,
                    form,
                    &mut sink,
                )?;
                form = match (walked, form) {
                    (Walked::Finished, RowForm::Source(_)) => {
                        break SavedAs::SourceEncoding {
                            encoding: source.encoding,
                        };
                    }
                    (Walked::Finished, _) => break SavedAs::Utf8,
                    (Walked::Lossy, _) => RowForm::Source(raw),
                    (Walked::SourceChanged, _) => RowForm::Text,
                };
            };
            // Still registered, so a `cancel_read` that raced the last write lands here.
            if cancel.load(Ordering::Relaxed) {
                return Err(ViewerError::Cancelled);
            }
            std::fs::rename(tmp_path, dest_path).map_err(|e| ViewerError::Io {
                message: e.to_string().into(),
            })?;
            Ok(saved)
        });

        if landed.is_err() {
            // Best-effort cleanup; ignore secondary errors.
            let _ = std::fs::remove_file(tmp_path);
        }
        landed
    }
}
