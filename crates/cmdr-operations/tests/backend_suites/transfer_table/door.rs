//! What a cell holds an operation still with, so its pause, cancel, or rollback lands at a place
//! it knows and never after a guess at the time.
//!
//! [`Door`] stands in front of the drive the engine reads from ([`Door::before`]) and holds the first of
//! these it meets:
//!
//! - halfway through the big file's bytes, on their way through Cmdr;
//! - the big file's copy on the drive itself (a server's own copy), at the drive's first stop between two
//!   pieces, or once the drive has made the copy and before the engine hears of it;
//! - a picked item's rename, for a move within one drive, before the drive hears of it.
//!
//! A copy or a move within the local disk asks no volume for its bytes, and neither does a compress of
//! what's on it, so there the door sits in what the engine tells its listener
//! ([`Door::before_the_listener`]).
//!
//! Everything else goes to the real drive untouched.

use std::ops::ControlFlow;
use std::pin::Pin;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex, PoisonError};

use cmdr_fs::app_path::AppPath;
use cmdr_fs::metadata::{CarriedMetadata, MetadataAsk, MetadataClasses};
use cmdr_fs::volume::{
    LaneKey, ScanStop, ServerCopyProgress, SourceVersion, StoredProgress, StreamLength, StreamWritten, Volume,
    VolumeError, VolumeReadStream, WriteMode,
};
use cmdr_operations::testing::{CollectorEventSink, HeardEvent, WithEffects, forward_volume_methods};
use cmdr_operations::{OperationEventSink, WriteOperationPhase};

use super::cell::PairOp;
use super::tree::{self, Tree};

/// The most bytes one read hands over, so the big file always has several reads left after its middle
/// and a pause has somewhere to land. A phone would hand over the whole file at once.
const PIECE: usize = 256 * 1024;

type Opening<'a> = Pin<Box<dyn Future<Output = Result<Box<dyn VolumeReadStream>, VolumeError>> + Send + 'a>>;

/// Holds one operation, once, until it's opened.
#[derive(Clone)]
pub(super) struct Door(Arc<Inner>);

struct Inner {
    /// What it holds.
    op: PairOp,
    /// How big the big file is.
    big: usize,
    /// Something stands at it, or stood.
    reached: AtomicBool,
    /// What it holds is a rename, so nothing has landed yet.
    before_a_rename: AtomicBool,
    open: Mutex<bool>,
    opened: Condvar,
    opened_async: tokio::sync::watch::Sender<bool>,
    /// The operation was told to pause, and not yet to go on.
    paused: AtomicBool,
    /// Reads of the big file that began in that time.
    read_while_paused: AtomicU64,
}

impl Door {
    pub(super) fn new(op: PairOp, carried: Tree) -> Self {
        Self(Arc::new(Inner {
            op,
            big: carried.big,
            reached: AtomicBool::new(false),
            before_a_rename: AtomicBool::new(false),
            open: Mutex::new(false),
            opened: Condvar::new(),
            opened_async: tokio::sync::watch::Sender::new(false),
            paused: AtomicBool::new(false),
            read_while_paused: AtomicU64::new(0),
        }))
    }

    /// `volume`, with this door in front of it.
    pub(super) fn before(&self, volume: Arc<dyn Volume>) -> Arc<dyn Volume> {
        Arc::new(BehindADoor {
            inner: volume,
            door: self.clone(),
        })
    }

    /// `events`, with this door in what the engine says of files on this computer: once a part of the big
    /// file is copied or packed, or once the first picked item is renamed. The engine says both on the
    /// thread that does the work, so it stands still until the listener returns.
    pub(super) fn before_the_listener(&self, events: Arc<CollectorEventSink>) -> Arc<dyn OperationEventSink> {
        let door = self.clone();
        let big = self.0.big as u64;
        // The big file is nearly all of the bytes, so the count alone says that it's on its way.
        events.on_progress(move |event| {
            let moves_bytes = matches!(
                event.phase,
                WriteOperationPhase::Copying | WriteOperationPhase::Compressing
            );
            if moves_bytes && (big / 3..big).contains(&event.bytes_done) {
                door.hold_this_thread();
            }
        });
        // A rename has no middle, and neither has an APFS clone, which is how a Mac copies within its disk.
        let is_one_call = match self.0.op {
            PairOp::Move => true,
            PairOp::Copy => cfg!(target_os = "macos"),
            PairOp::Compress => false,
        };
        let door = self.clone();
        Arc::new(WithEffects {
            inner: events,
            effects: Box::new(move |event| {
                if is_one_call && matches!(event, HeardEvent::SourceItemDone(_)) {
                    door.hold_this_thread();
                }
            }),
        })
    }

    /// Whether the operation has come to it.
    pub(super) fn reached(&self) -> bool {
        self.0.reached.load(Ordering::SeqCst)
    }

    /// Whether it holds a rename.
    pub(super) fn is_before_a_rename(&self) -> bool {
        self.0.before_a_rename.load(Ordering::SeqCst)
    }

    /// Lets the operation go on, for good.
    pub(super) fn open(&self) {
        *self.0.open.lock().unwrap_or_else(PoisonError::into_inner) = true;
        self.0.opened.notify_all();
        self.0.opened_async.send_replace(true);
    }

    /// Says that the operation is to stand still from now on, or no longer.
    pub(super) fn set_paused(&self, paused: bool) {
        self.0.paused.store(paused, Ordering::SeqCst);
    }

    /// How many reads of the big file began while it was to stand still.
    pub(super) fn read_while_paused(&self) -> u64 {
        self.0.read_while_paused.load(Ordering::SeqCst)
    }

    async fn hold(&self) {
        self.0.reached.store(true, Ordering::SeqCst);
        let mut opened = self.0.opened_async.subscribe();
        // The sender lives in `self`, so this ends only by opening.
        let _ = opened.wait_for(|open| *open).await;
    }

    fn hold_this_thread(&self) {
        self.0.reached.store(true, Ordering::SeqCst);
        let open = self.0.open.lock().unwrap_or_else(PoisonError::into_inner);
        let held = self.0.opened.wait_while(open, |open| !*open);
        drop(held.unwrap_or_else(PoisonError::into_inner));
    }

    fn note_a_read(&self) {
        if self.0.paused.load(Ordering::SeqCst) {
            self.0.read_while_paused.fetch_add(1, Ordering::SeqCst);
        }
    }
}

/// A real drive with a [`Door`] in front.
struct BehindADoor {
    inner: Arc<dyn Volume>,
    door: Door,
}

impl BehindADoor {
    /// `opening`'s stream, with the door in its middle when it's the big file's.
    fn held<'a>(&'a self, path: &'a AppPath, opening: Opening<'a>) -> Opening<'a> {
        if !tree::is_the_big_file(path) {
            return opening;
        }
        Box::pin(async move {
            let stream: Box<dyn VolumeReadStream> = Box::new(HeldHalfway {
                inner: opening.await?,
                door: self.door.clone(),
                chunk: Vec::new(),
                taken: 0,
                given: 0,
            });
            Ok(stream)
        })
    }
}

forward_volume_methods!(impl Volume for BehindADoor, inner => every_other_method {
    // The real drive's, so a backend still recognizes one of its own.
    fn as_any(&self) -> &dyn std::any::Any {
        self.inner.as_any()
    }

    fn open_read_stream<'a>(&'a self, path: &'a AppPath) -> Opening<'a> {
        self.held(path, self.inner.open_read_stream(path))
    }

    fn open_read_stream_with_hint<'a>(&'a self, path: &'a AppPath, size_hint: Option<u64>) -> Opening<'a> {
        self.held(path, self.inner.open_read_stream_with_hint(path, size_hint))
    }

    fn open_read_stream_for_copy<'a>(
        &'a self,
        path: &'a AppPath,
        size_hint: Option<u64>,
        ask: MetadataAsk,
    ) -> Opening<'a> {
        self.held(path, self.inner.open_read_stream_for_copy(path, size_hint, ask))
    }

    fn copy_on_server<'a>(
        &'a self,
        source: &'a dyn Volume,
        from: &'a AppPath,
        to: &'a AppPath,
        mode: WriteMode,
        progress: &'a dyn ServerCopyProgress,
    ) -> Pin<Box<dyn Future<Output = Result<StreamWritten, VolumeError>> + Send + 'a>> {
        // Its own drive at both ends, known by address: the drive behind the door has to see itself.
        let is_this_one = std::ptr::addr_eq(source as *const dyn Volume, self as *const Self);
        let source = if is_this_one { &*self.inner } else { source };
        Box::pin(async move {
            if !tree::is_the_big_file(from) {
                return self.inner.copy_on_server(source, from, to, mode, progress).await;
            }
            let held = HeldBetweenPieces {
                engine: progress,
                door: &self.door,
                started: AtomicBool::new(false),
            };
            let copied = self.inner.copy_on_server(source, from, to, mode, &held).await;
            if copied.is_ok() {
                self.door.hold().await;
            }
            copied
        })
    }

    fn rename<'a>(
        &'a self,
        from: &'a AppPath,
        to: &'a AppPath,
        force: bool,
    ) -> Pin<Box<dyn Future<Output = Result<(), VolumeError>> + Send + 'a>> {
        Box::pin(async move {
            if tree::is_picked(from) {
                self.door.0.before_a_rename.store(true, Ordering::SeqCst);
                self.door.hold().await;
            }
            self.inner.rename(from, to, force).await
        })
    }
});

/// The big file's bytes in pieces of at most [`PIECE`], with the door before the first one past the
/// middle.
struct HeldHalfway {
    inner: Box<dyn VolumeReadStream>,
    door: Door,
    /// The drive's own last chunk, and how much of it went out.
    chunk: Vec<u8>,
    taken: usize,
    given: usize,
}

impl VolumeReadStream for HeldHalfway {
    fn next_chunk(&mut self) -> Pin<Box<dyn Future<Output = Option<Result<Vec<u8>, VolumeError>>> + Send + '_>> {
        Box::pin(async move {
            self.door.note_a_read();
            if self.given >= self.door.0.big / 2 {
                self.door.hold().await;
            }
            while self.taken == self.chunk.len() {
                match self.inner.next_chunk().await? {
                    Ok(chunk) => (self.chunk, self.taken) = (chunk, 0),
                    Err(e) => return Some(Err(e)),
                }
            }
            let end = self.chunk.len().min(self.taken + PIECE);
            let piece = self.chunk[self.taken..end].to_vec();
            self.taken = end;
            self.given += piece.len();
            Some(Ok(piece))
        })
    }

    fn bytes_read(&self) -> u64 {
        self.given as u64
    }

    fn total_size(&self) -> StreamLength {
        self.inner.total_size()
    }

    fn modified_at(&self) -> Option<std::time::SystemTime> {
        self.inner.modified_at()
    }

    fn metadata(&self, wanted: MetadataClasses) -> CarriedMetadata {
        self.inner.metadata(wanted)
    }

    fn metadata_outline(&self, wanted: MetadataClasses) -> CarriedMetadata {
        self.inner.metadata_outline(wanted)
    }

    fn stop_signal(&self) -> ScanStop {
        self.inner.stop_signal()
    }

    fn reads_through(&self) -> Option<LaneKey> {
        self.inner.reads_through()
    }

    fn source_version(&self) -> Option<SourceVersion> {
        self.inner.source_version()
    }

    fn stored_progress(&self) -> Option<StoredProgress> {
        self.inner.stored_progress()
    }

    fn cancel_and_release(&mut self) -> Pin<Box<dyn Future<Output = ()> + Send + '_>> {
        self.inner.cancel_and_release()
    }
}

/// The engine's own word to a drive that copies the big file itself, with the door at its first stop
/// after some of the bytes are there.
struct HeldBetweenPieces<'a> {
    engine: &'a dyn ServerCopyProgress,
    door: &'a Door,
    started: AtomicBool,
}

impl ServerCopyProgress for HeldBetweenPieces<'_> {
    fn advanced(&self, done: u64, total: u64) -> ControlFlow<()> {
        if done > 0 {
            self.started.store(true, Ordering::SeqCst);
        }
        self.engine.advanced(done, total)
    }

    fn checkpoint(&self) -> Pin<Box<dyn Future<Output = ControlFlow<()>> + Send + '_>> {
        Box::pin(async move {
            if self.started.load(Ordering::SeqCst) {
                self.door.hold().await;
            }
            self.engine.checkpoint().await
        })
    }
}
