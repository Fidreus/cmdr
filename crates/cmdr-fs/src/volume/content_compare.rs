//! Compares two files byte for byte, each on any volume: the one answer to "are
//! these the same file?" that a clash's prompt, folder sync, and Ask Cmdr's
//! `find_copies` all ask.
//!
//! The contract:
//!
//! - Both files are listed at `expected_size`. A stream declaring any other
//!   length (`StreamLength::Known`) is `Differs` before a byte is read. Two files
//!   of 0 bytes are opened and read like any others.
//! - The bytes are compared in lockstep, re-sliced so differently sized chunks
//!   line up, stopping at the first differing byte or a side that ends early.
//! - Two sides that end together short of `expected_size` are `Unreadable`,
//!   ❌ never `Same`: a read that stops early on both (a backend capping its
//!   reads, MTP's empty-chunk terminator) vouches for bytes nobody compared.
//! - A read that fails or goes silent past [`READ_STALL_LIMIT`] is
//!   `Unreadable(side)`, ❌ never `Differs`.
//! - ❌ A read is never dropped mid-chunk (that wedges MTP): every read runs in
//!   a detached task on the caller's runtime, and the comparison only ever stops
//!   waiting on a CHANNEL. A stopped comparison drops its end; the task finishes
//!   the read in flight, lets go of the stream (`cancel_and_release`), and ends.
//! - Cancel is checked between chunks and while waiting for one; a cancelled
//!   comparison answers nothing (`None`), never a verdict.
//! - **Two sides that may be on one phone read in turns** ([`shares_one_pipe`]):
//!   ❌ never two live streams on one MTP device, whose read session holds it
//!   between chunks, so the second stream would wait on the first forever.
//!
//! It needs only `rt`'s spawn and clock, so it builds for the browser. Why each
//! choice: `DETAILS.md` § "Comparing two files' contents".

use std::sync::Arc;
use std::time::Duration;

use tokio::sync::{mpsc, oneshot};
use tokio_util::sync::CancellationToken;

use crate::app_path::AppPath;
use crate::log_error::LogError;
use crate::log_private::LogPrivate;
use crate::rt::Runtime;
use crate::volume::{BackendKind, StreamLength, Volume, VolumeError, VolumeReadStream};

/// How long a read may go without delivering a chunk (or, in turns, a window)
/// before its side counts as unreadable. A sleeping NAS wakes within it, a dead
/// mount never does.
const READ_STALL_LIMIT: Duration = Duration::from_secs(120);

/// Chunks each reader may hold ready ahead of the comparison: enough that both
/// sides read while the other is compared, little enough that memory stays at a
/// few chunks.
const READ_AHEAD: usize = 2;

/// The bytes one turn reads of one side when the two read in turns: large
/// enough that a phone's per-request cost amortizes, small enough that both
/// windows sit in memory at once without notice.
const TURN_WINDOW: usize = 4 * 1024 * 1024;

/// Which of the two files a verdict is about, in the order
/// [`compare_files`] took them.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CompareSide {
    /// The first file.
    Left,
    /// The second file.
    Right,
}

/// What comparing two files' bytes found.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ContentVerdict {
    /// Every byte matched, and both ended together.
    Same,
    /// A byte, or the length, differs.
    Differs,
    /// This side couldn't be read (an open or a read failed, or it went silent
    /// past the stall limit), so nothing is known about the bytes.
    Unreadable(CompareSide),
}

/// Compares `left` and `right` (each a volume and a file on it) byte for byte.
///
/// `expected_size` is the size both sides listed. `on_bytes` hears each run of
/// bytes compared (per chunk; a caller throttles what it shows). `None` when
/// `cancel` fired first.
///
/// Reads run as detached tasks on `runtime`, so a comparison can stop at any
/// moment without dropping a read mid-chunk.
pub async fn compare_files(
    left: (&Arc<dyn Volume>, &AppPath),
    right: (&Arc<dyn Volume>, &AppPath),
    expected_size: u64,
    runtime: &Runtime,
    cancel: &CancellationToken,
    on_bytes: &(dyn Fn(u64) + Sync),
) -> Option<ContentVerdict> {
    if cancel.is_cancelled() {
        return None;
    }
    let waits = Waits {
        cancel,
        stall_limit: READ_STALL_LIMIT,
    };
    if shares_one_pipe(&**left.0, &**right.0) {
        return compare_in_turns(left, right, expected_size, runtime, &waits, on_bytes).await;
    }
    let mut left = Reader::start(CompareSide::Left, left, expected_size, runtime);
    let mut right = Reader::start(CompareSide::Right, right, expected_size, runtime);
    compare_streams(&mut left, &mut right, expected_size, &waits, on_bytes).await
}

/// Whether two volumes are one MTP device, so two live streams would queue on
/// each other: a phone facing itself, or its other storage. ❌ Not two phones:
/// turns need positioned reads, which some MTP devices lack, and streams don't.
///
/// ❌ Not every `max_concurrent_ops() == 1` volume: an archive is one, holds no
/// session between chunks, and would decompress from the start once per window.
fn shares_one_pipe(left: &dyn Volume, right: &dyn Volume) -> bool {
    left.backend_kind() == BackendKind::Mtp
        && right.backend_kind() == BackendKind::Mtp
        && left.lane_key() == right.lane_key()
}

/// The lockstep comparison over two started readers.
async fn compare_streams(
    left: &mut Reader,
    right: &mut Reader,
    expected_size: u64,
    waits: &Waits<'_>,
    on_bytes: &(dyn Fn(u64) + Sync),
) -> Option<ContentVerdict> {
    let (left_open, right_open) = tokio::join!(left.opened(waits), right.opened(waits));
    for (side, opened) in [(CompareSide::Left, left_open), (CompareSide::Right, right_open)] {
        match opened {
            Opened::Stopped => return None,
            Opened::Failed => return Some(ContentVerdict::Unreadable(side)),
            Opened::Length(StreamLength::Known(len)) if len != expected_size => return Some(ContentVerdict::Differs),
            Opened::Length(_) => {}
        }
    }
    left.proceed();
    right.proceed();

    let mut compared = 0u64;
    loop {
        if waits.cancel.is_cancelled() {
            return None;
        }
        let (left_fill, right_fill) = tokio::join!(left.fill(waits), right.fill(waits));
        for fill in [left_fill, right_fill] {
            match fill {
                Fill::Stopped => return None,
                Fill::Failed(side) => return Some(ContentVerdict::Unreadable(side)),
                Fill::Ready => {}
            }
        }
        let (ours, theirs) = (left.pending(), right.pending());
        match (ours.is_empty(), theirs.is_empty()) {
            (true, true) => return Some(ended_together(compared, expected_size)),
            // One ended while the other still has bytes: a short read.
            (true, false) | (false, true) => return Some(ContentVerdict::Differs),
            (false, false) => {}
        }
        let run = ours.len().min(theirs.len());
        if ours[..run] != theirs[..run] {
            return Some(ContentVerdict::Differs);
        }
        left.consume(run);
        right.consume(run);
        compared += run as u64;
        on_bytes(run as u64);
    }
}

/// The answer for two sides that matched to the end of both, `compared` bytes in:
/// the same, unless that isn't where they should end. Nothing says which side
/// stopped early, so the left one takes the blame.
fn ended_together(compared: u64, expected_size: u64) -> ContentVerdict {
    if compared == expected_size {
        ContentVerdict::Same
    } else {
        ContentVerdict::Unreadable(CompareSide::Left)
    }
}

/// The comparison for two sides on one pipe: a window of the left, THEN the
/// same window of the right, each read whole before the other starts.
async fn compare_in_turns(
    left: (&Arc<dyn Volume>, &AppPath),
    right: (&Arc<dyn Volume>, &AppPath),
    expected_size: u64,
    runtime: &Runtime,
    waits: &Waits<'_>,
    on_bytes: &(dyn Fn(u64) + Sync),
) -> Option<ContentVerdict> {
    let mut offset = 0u64;
    loop {
        if waits.cancel.is_cancelled() {
            return None;
        }
        let ours = match read_turn(left, offset, runtime, waits).await {
            Turn::Bytes(bytes) => bytes,
            Turn::Failed => return Some(ContentVerdict::Unreadable(CompareSide::Left)),
            Turn::Stopped => return None,
        };
        let theirs = match read_turn(right, offset, runtime, waits).await {
            Turn::Bytes(bytes) => bytes,
            Turn::Failed => return Some(ContentVerdict::Unreadable(CompareSide::Right)),
            Turn::Stopped => return None,
        };
        let run = ours.len().min(theirs.len());
        if ours[..run] != theirs[..run] || ours.len() != theirs.len() {
            return Some(ContentVerdict::Differs);
        }
        if run > 0 {
            on_bytes(run as u64);
        }
        offset += run as u64;
        // A short window is the end of both files.
        if run < TURN_WINDOW {
            return Some(ended_together(offset, expected_size));
        }
    }
}

enum Turn {
    Bytes(Vec<u8>),
    Failed,
    Stopped,
}

/// One window of one side, a positioned read in a detached task: the wait gives up
/// on the channel, ❌ never on the read. A device without positioned reads can't be
/// compared with itself, and reads as unreadable.
async fn read_turn(
    (volume, path): (&Arc<dyn Volume>, &AppPath),
    offset: u64,
    runtime: &Runtime,
    waits: &Waits<'_>,
) -> Turn {
    let (send, answer) = oneshot::channel();
    let volume = Arc::clone(volume);
    let owned = path.to_owned();
    // Detached on purpose: a comparison that stops drops `answer`, and this task
    // finishes its read and answers nobody.
    drop(runtime.spawn(async move {
        let read = volume.read_range(&owned, offset, TURN_WINDOW).await;
        if let Err(error) = &read {
            failed(&owned, error);
        }
        let _ = send.send(read);
    }));
    tokio::select! {
        biased;
        () = waits.cancel.cancelled() => Turn::Stopped,
        got = crate::rt::time::timeout(waits.stall_limit, answer) => match got {
            Ok(Ok(Ok(bytes))) => Turn::Bytes(bytes),
            // The read failed, the task died without a word, or nothing came in time.
            Ok(Ok(Err(_)) | Err(_)) | Err(_) => Turn::Failed,
        },
    }
}

/// What a comparison waits under: the caller's Cancel and the stall limit.
struct Waits<'a> {
    cancel: &'a CancellationToken,
    stall_limit: Duration,
}

/// What a reader task sends.
enum Piece {
    /// The stream opened, declaring this length.
    Opened(StreamLength),
    /// The next bytes.
    Chunk(Vec<u8>),
    /// The stream ended.
    End,
    /// The open or a read failed (logged by the reader).
    Failed,
}

enum Opened {
    Length(StreamLength),
    Failed,
    Stopped,
}

enum Fill {
    /// Bytes are buffered, or the stream ended.
    Ready,
    Failed(CompareSide),
    Stopped,
}

/// One side's stream as the comparison sees it: a channel from its reader task,
/// and the chunk being compared.
struct Reader {
    side: CompareSide,
    pieces: mpsc::Receiver<Piece>,
    /// Lets the task read past the open, once both declared lengths agree.
    go: Option<oneshot::Sender<()>>,
    chunk: Vec<u8>,
    at: usize,
    ended: bool,
}

impl Reader {
    /// Opens `path` and reads it ahead in its own task on `runtime`.
    fn start(side: CompareSide, (volume, path): (&Arc<dyn Volume>, &AppPath), size: u64, runtime: &Runtime) -> Self {
        let (send, pieces) = mpsc::channel(READ_AHEAD);
        let (go, gone_ahead) = oneshot::channel::<()>();
        let volume = Arc::clone(volume);
        let path = path.to_owned();
        // Detached on purpose: the comparison drops its end of the channel when it
        // stops, and this task notices at its next send, after the read in flight.
        drop(runtime.spawn(async move {
            // The foreground open, hinted: SMB reads a small file in one compound
            // round trip. `_for_scan` belongs inside a scan session, which this isn't.
            let mut stream = match volume.open_read_stream_with_hint(&path, Some(size)).await {
                Ok(stream) => stream,
                Err(error) => {
                    failed(&path, &error);
                    let _ = send.send(Piece::Failed).await;
                    return;
                }
            };
            let opened = send.send(Piece::Opened(stream.total_size())).await.is_ok();
            // Not a byte read until the comparison knows the lengths agree.
            if !opened || gone_ahead.await.is_err() {
                stream.cancel_and_release().await;
                return;
            }
            let mut next = read_piece(&path, stream.as_mut()).await;
            loop {
                let last = matches!(next, Piece::End | Piece::Failed);
                if send.send(next).await.is_err() {
                    // Nobody's comparing any more: let go of what the stream holds
                    // (MTP's device session) rather than waiting for the drop.
                    stream.cancel_and_release().await;
                    return;
                }
                if last {
                    return;
                }
                next = read_piece(&path, stream.as_mut()).await;
            }
        }));
        Self {
            side,
            pieces,
            go: Some(go),
            chunk: Vec::new(),
            at: 0,
            ended: false,
        }
    }

    /// Lets the reader go on past the open.
    fn proceed(&mut self) {
        if let Some(go) = self.go.take() {
            let _ = go.send(());
        }
    }

    async fn opened(&mut self, waits: &Waits<'_>) -> Opened {
        match self.receive(waits).await {
            Received::Piece(Piece::Opened(length)) => Opened::Length(length),
            Received::Stopped => Opened::Stopped,
            Received::Piece(_) | Received::Silent => Opened::Failed,
        }
    }

    /// Makes sure bytes are buffered, unless the stream has ended.
    async fn fill(&mut self, waits: &Waits<'_>) -> Fill {
        while self.at >= self.chunk.len() && !self.ended {
            match self.receive(waits).await {
                Received::Piece(Piece::Chunk(chunk)) => {
                    self.chunk = chunk;
                    self.at = 0;
                }
                Received::Piece(Piece::End) => self.ended = true,
                Received::Stopped => return Fill::Stopped,
                Received::Piece(Piece::Failed | Piece::Opened(_)) | Received::Silent => {
                    return Fill::Failed(self.side);
                }
            }
        }
        Fill::Ready
    }

    fn pending(&self) -> &[u8] {
        &self.chunk[self.at..]
    }

    fn consume(&mut self, bytes: usize) {
        self.at += bytes;
    }

    /// The next piece, unless Cancel fires or the reader goes silent first.
    /// Dropping the `recv` on either loses nothing: it's cancel-safe, and the
    /// read it waits on runs in the reader's own task.
    async fn receive(&mut self, waits: &Waits<'_>) -> Received {
        tokio::select! {
            biased;
            () = waits.cancel.cancelled() => Received::Stopped,
            got = crate::rt::time::timeout(waits.stall_limit, self.pieces.recv()) => match got {
                Ok(Some(piece)) => Received::Piece(piece),
                // The task ended without a word (it panicked), or nothing came in time.
                Ok(None) | Err(_) => Received::Silent,
            },
        }
    }
}

/// The stream's next chunk as a piece to send.
async fn read_piece(path: &AppPath, stream: &mut dyn VolumeReadStream) -> Piece {
    match stream.next_chunk().await {
        Some(Ok(chunk)) => Piece::Chunk(chunk),
        Some(Err(error)) => {
            failed(path, &error);
            Piece::Failed
        }
        None => Piece::End,
    }
}

fn failed(path: &AppPath, error: &VolumeError) {
    log::debug!(
        "content compare: can't read {}: {}",
        LogPrivate::file_path(path),
        LogError(error)
    );
}

enum Received {
    Piece(Piece),
    Silent,
    Stopped,
}

#[cfg(test)]
#[path = "content_compare_test.rs"]
mod tests;
