//! One-pass subtree extraction for SEQUENTIAL archives (compressed tar, 7z).
//!
//! A per-entry read of a sequential archive re-decodes the whole prefix in front
//! of each entry ([`super::format::ArchiveFormat::is_sequential`]), so extracting
//! a subtree file-by-file is O(n²). The one-pass path decodes the stream ONCE: a
//! `spawn_blocking` producer (`tar::stream_subtree` / `sevenz::stream_subtree`,
//! picked by the index's `EntryStore`) drives a single decoder over the archive
//! and, for each wanted FILE member (in ARCHIVE order), emits a header frame,
//! its data chunks, and an end frame through one bounded channel. This module is that
//! channel: the producer's send side ([`SubtreeTx`]) and the consumer
//! ([`SubtreeExtractReader`]), which pulls members one at a time and streams each
//! member's bytes to the destination's safe-write path. It knows no format.
//!
//! **Files only.** The producer yields file (and symlink) members, never
//! directories: the directory structure comes from the parsed tree (cheap, no
//! decode), so the copy engine creates the destination folders from the index and
//! reserves this one-pass decode for the byte-carrying entries. That also sidesteps
//! synthetic directories (implied by a file prefix, with no archive entry) and
//! empty explicit directories, which the tree has but the byte stream doesn't.
//!
//! **A member ends on its END frame**, which the producer sends only once the
//! member's integrity check passed (a checksum's verdict can come after its
//! last byte), ❌ never on the next header: a member decoded and dropped
//! between two wanted ones may fail, and that failure belongs to the extract
//! (the next [`SubtreeExtractReader::next_member`]), never to the finished file
//! before it. A stream that moves on or closes mid-member is `Corrupt`.
//!
//! **Cancellation** is drop-based, like [`super::reader::ArchiveEntryReader`]:
//! dropping the reader drops the channel receiver, so the producer's next `send`
//! fails and it stops decoding.

use tokio::sync::mpsc;

use cmdr_fs::metadata::Xattr;

use super::error::ArchiveError;

/// Channel depth for the member/chunk frame stream. Peak in-flight decoded
/// memory is `CHANNEL_CAPACITY × CHUNK_SIZE`, independent of the subtree's size.
const CHANNEL_CAPACITY: usize = 4;

/// One file member the one-pass extractor yields: its sanitized inner path,
/// uncompressed size, and date, all from the parsed tree (so the size matches the
/// copy scan totals and the date matches the listing).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SubtreeMember {
    /// Sanitized inner path (the index key), `/`-separated, no surrounding slashes.
    pub inner_path: String,
    /// Uncompressed size in bytes.
    pub size: u64,
    /// Last-modified time as a Unix timestamp in seconds, as the tree recorded
    /// it, so an extracted file keeps the member's date.
    pub modified: Option<i64>,
    /// The permission bits the archive recorded, so an extracted executable
    /// stays one. `None` when the format recorded none.
    pub mode: Option<u32>,
    /// The xattrs the archive carries for the member (its pax records and its
    /// paired `._name` sidecar), which the parse already read.
    pub xattrs: Vec<Xattr>,
}

/// The frames the producer sends over the single channel: a member header, that
/// member's data chunks, its end, then the next member header, and so on.
pub(super) enum SubtreeFrame {
    Member(SubtreeMember),
    Chunk(Vec<u8>),
    /// The current member's bytes are all out and its integrity check passed.
    End,
}

/// The producer's send side. Blocking sends (used only from the `spawn_blocking`
/// producer thread); each returns `false` once the consumer has dropped the
/// reader, so the producer stops decoding (the cancel path).
pub(super) struct SubtreeTx(mpsc::Sender<Result<SubtreeFrame, ArchiveError>>);

impl SubtreeTx {
    /// Announces the next file member. Returns `false` if the consumer is gone.
    pub(super) fn send_member(&self, member: SubtreeMember) -> bool {
        self.0.blocking_send(Ok(SubtreeFrame::Member(member))).is_ok()
    }

    /// Sends one decoded data chunk of the current member. Returns `false` if the
    /// consumer is gone (matches [`pump_chunks`](super::reader::pump_chunks)'s
    /// `emit` contract).
    pub(super) fn send_chunk(&self, chunk: Vec<u8>) -> bool {
        self.0.blocking_send(Ok(SubtreeFrame::Chunk(chunk))).is_ok()
    }

    /// Ends the current member, sent only once its integrity check passed (a
    /// failed one sends the error instead). Returns `false` if the consumer is
    /// gone.
    pub(super) fn send_end(&self) -> bool {
        self.0.blocking_send(Ok(SubtreeFrame::End)).is_ok()
    }

    /// Reports a decode / byte-source failure to the consumer (best-effort).
    pub(super) fn send_err(&self, err: ArchiveError) {
        let _ = self.0.blocking_send(Err(err));
    }

    /// Whether the consumer dropped the reader. A producer decoding a member
    /// nobody wants (to advance a solid stream) sends nothing, so it asks this
    /// instead of waiting for a failed send; `pump_chunks` returns `Ok` either
    /// way, so a producer that would decode further before its next send (a
    /// cabinet skipping to the next file in its folder) asks it too.
    pub(super) fn is_closed(&self) -> bool {
        self.0.is_closed()
    }
}

/// The consumer side of the one-pass extractor: pull members with
/// [`next_member`](Self::next_member), then drain each member's bytes with
/// [`next_chunk`](Self::next_chunk) before advancing.
pub struct SubtreeExtractReader {
    rx: mpsc::Receiver<Result<SubtreeFrame, ArchiveError>>,
    /// The bytes the current member still owes, `None` once its end frame came
    /// (or before the first member).
    open: Option<u64>,
    /// Whether the producer has finished (channel closed or errored).
    done: bool,
}

impl SubtreeExtractReader {
    /// A reader plus the send side its producer writes to. The format's producer
    /// (`EntryStore::spawn_subtree_extract` picks it) runs on `spawn_blocking`
    /// and owns the `SubtreeTx`; dropping it unsent closes the channel, so the
    /// reader yields no members.
    pub(super) fn channel() -> (Self, SubtreeTx) {
        let (tx, rx) = mpsc::channel(CHANNEL_CAPACITY);
        let reader = Self {
            rx,
            open: None,
            done: false,
        };
        (reader, SubtreeTx(tx))
    }

    /// A reader whose first [`next_member`](Self::next_member) fails with `err`,
    /// for a request refused before any producer starts. Callable from async
    /// code: the channel is empty, so the send can't block.
    pub(super) fn failed(err: ArchiveError) -> Self {
        let (reader, tx) = Self::channel();
        // An empty channel with room for `CHANNEL_CAPACITY` frames takes it.
        let _ = tx.0.try_send(Err(err));
        reader
    }

    /// Advances to the next file member (draining any unread chunks of the current
    /// one first), or `Ok(None)` at the end of the subtree.
    pub async fn next_member(&mut self) -> Result<Option<SubtreeMember>, ArchiveError> {
        // Skip the rest of the current member (the caller chose not to read it
        // fully), through its end, so the stream lines up on the next header.
        while self.open.is_some() {
            self.next_chunk().await?;
        }
        if self.done {
            return Ok(None);
        }
        match self.recv().await? {
            Some(SubtreeFrame::Member(member)) => {
                self.open = Some(member.size);
                Ok(Some(member))
            }
            // The producer always sends a member header before its chunks and
            // its end, so either with no open member is a protocol violation.
            Some(SubtreeFrame::Chunk(_) | SubtreeFrame::End) => self.broken("member data before its header"),
            None => Ok(None),
        }
    }

    /// The next decoded chunk of the CURRENT member, or `Ok(None)` at the
    /// member's end, which comes only after its integrity check passed. Call
    /// [`next_member`](Self::next_member) to advance after `None`.
    ///
    /// The member is held to the size its header declared: a chunk past it, or
    /// an end short of it, is `Corrupt`.
    pub async fn next_chunk(&mut self) -> Result<Option<Vec<u8>>, ArchiveError> {
        let Some(owed) = self.open else {
            return Ok(None);
        };
        match self.recv().await {
            Ok(Some(SubtreeFrame::Chunk(chunk))) => match owed.checked_sub(chunk.len() as u64) {
                Some(left) => {
                    self.open = Some(left);
                    Ok(Some(chunk))
                }
                None => self.broken("the producer sent more bytes than the member's size"),
            },
            Ok(Some(SubtreeFrame::End)) if owed == 0 => {
                self.open = None;
                Ok(None)
            }
            Ok(Some(SubtreeFrame::End)) => self.broken("a member ended short of its size"),
            // Without its end, nothing vouched for the member's bytes.
            Ok(Some(SubtreeFrame::Member(_))) => self.broken("the next member began before this one ended"),
            Ok(None) => self.broken("the stream ended mid-member"),
            Err(err) => {
                self.open = None;
                Err(err)
            }
        }
    }

    /// Fails the open member on a broken protocol, and the stream with it.
    fn broken<T>(&mut self, what: &str) -> Result<T, ArchiveError> {
        self.open = None;
        self.done = true;
        Err(ArchiveError::Corrupt(format!("subtree extract: {what}")))
    }

    /// Receives one frame, mapping a producer error to `Err` (and marking the
    /// stream done so no further frame is awaited).
    async fn recv(&mut self) -> Result<Option<SubtreeFrame>, ArchiveError> {
        match self.rx.recv().await {
            Some(Ok(frame)) => Ok(Some(frame)),
            Some(Err(err)) => {
                self.done = true;
                Err(err)
            }
            None => {
                self.done = true;
                Ok(None)
            }
        }
    }
}
