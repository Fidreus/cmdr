//! A test byte source that holds a producer mid-decode, so a test can drop the
//! reader while the producer is busy discarding a prefix (which sends nothing,
//! so the send-fails cancel path never fires), then count what it reads after.
//!
//! Every wait is a condition or a channel with a generous timeout, so the tests
//! never sleep and never race: [`Gate::wait_reached`] returns once a read covered
//! the gate's byte, and [`Gate::wait_released`] once the producer dropped its
//! last handle on the source (it stopped).

use std::io;
use std::ops::Range;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{self, RecvTimeoutError};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use super::source::ArchiveByteSource;

/// How long a test waits for the producer before calling it stuck.
const PATIENCE: Duration = Duration::from_secs(60);

#[derive(Default)]
struct State {
    reached: bool,
    open: bool,
}

/// What the source and the test's [`Gate`] share. The test holds no handle on
/// the source itself, so the source's drop tells it the producer is done.
#[derive(Default)]
struct Shared {
    state: Mutex<State>,
    changed: Condvar,
    read_after_open: AtomicU64,
    ranges_after_open: Mutex<Vec<Range<u64>>>,
}

impl Shared {
    fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// An in-memory archive whose first read covering byte `gate_at` blocks until
/// the test opens the gate.
pub(super) struct GatedSource {
    bytes: Vec<u8>,
    gate_at: u64,
    shared: Arc<Shared>,
    /// Dropped with the source, which disconnects [`Gate::wait_released`].
    _alive: Mutex<mpsc::Sender<()>>,
}

/// The test's side of a [`GatedSource`].
pub(super) struct Gate {
    shared: Arc<Shared>,
    released: mpsc::Receiver<()>,
}

impl GatedSource {
    /// The source to hand the producer, and the test's gate on it.
    pub(super) fn with_gate(bytes: Vec<u8>, gate_at: u64) -> (Arc<dyn ArchiveByteSource>, Gate) {
        let (alive, released) = mpsc::channel();
        let shared = Arc::new(Shared::default());
        let source = Arc::new(Self {
            bytes,
            gate_at,
            shared: Arc::clone(&shared),
            _alive: Mutex::new(alive),
        });
        (source, Gate { shared, released })
    }
}

impl Gate {
    /// Blocks until a read covered the gate; `false` if none did in time.
    pub(super) fn wait_reached(&self) -> bool {
        let state = self.shared.lock();
        let (state, _) = self
            .shared
            .changed
            .wait_timeout_while(state, PATIENCE, |state| !state.reached)
            .unwrap_or_else(PoisonError::into_inner);
        state.reached
    }

    /// Lets the held read (and every later one) through.
    pub(super) fn open(&self) {
        self.shared.lock().open = true;
        self.shared.changed.notify_all();
    }

    /// Blocks until every handle on the source is gone; `false` if the producer
    /// still held one after the timeout (it kept working).
    pub(super) fn wait_released(&self) -> bool {
        matches!(
            self.released.recv_timeout(PATIENCE),
            Err(RecvTimeoutError::Disconnected)
        )
    }

    /// Bytes read since the gate opened.
    pub(super) fn read_after_open(&self) -> u64 {
        self.shared.read_after_open.load(Ordering::SeqCst)
    }

    /// Every range read since the gate opened.
    pub(super) fn ranges_after_open(&self) -> Vec<Range<u64>> {
        self.shared
            .ranges_after_open
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    /// Holds until the producer is at the gate, runs `drop_consumer`, opens the
    /// gate, and waits for the producer to let go of the source.
    pub(super) fn drop_at_gate(&self, drop_consumer: impl FnOnce()) {
        tokio::task::block_in_place(|| {
            assert!(self.wait_reached(), "the producer reached the gate");
            drop_consumer();
            self.open();
            assert!(self.wait_released(), "the producer stopped and let go of the source");
        });
    }

    /// The whole check: once the producer is held mid-prefix, `drop_consumer`
    /// runs, the gate opens, and the producer must stop within `budget` more
    /// bytes instead of decoding the rest. Blocks the calling worker, so a
    /// multi-thread runtime's test calls it.
    pub(super) fn assert_stops_after(&self, drop_consumer: impl FnOnce(), budget: u64) {
        self.drop_at_gate(drop_consumer);
        let read = self.read_after_open();
        assert!(read < budget, "bytes read after the consumer dropped: {read}");
    }
}

impl ArchiveByteSource for GatedSource {
    fn size(&self) -> u64 {
        self.bytes.len() as u64
    }

    fn read_at(&self, offset: u64, buf: &mut [u8]) -> io::Result<usize> {
        let end = offset.saturating_add(buf.len() as u64);
        let opened = {
            let mut state = self.shared.lock();
            // Only a read covering the gate's byte holds: a 7z reads its header
            // at the END first, which mustn't count as being mid-prefix.
            if (offset..end).contains(&self.gate_at) && !state.open {
                state.reached = true;
                self.shared.changed.notify_all();
                state = self
                    .shared
                    .changed
                    .wait_while(state, |state| !state.open)
                    .unwrap_or_else(PoisonError::into_inner);
            }
            state.open
        };
        let start = (offset as usize).min(self.bytes.len());
        let n = (self.bytes.len() - start).min(buf.len());
        buf[..n].copy_from_slice(&self.bytes[start..start + n]);
        if opened {
            self.shared.read_after_open.fetch_add(n as u64, Ordering::SeqCst);
            self.shared
                .ranges_after_open
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .push(offset..offset + n as u64);
        }
        Ok(n)
    }
}

/// `len` bytes no codec can shrink (a xorshift stream), so packed sizes track
/// unpacked ones and the bytes a producer reads track what it decodes.
pub(super) fn incompressible(len: usize, seed: u64) -> Vec<u8> {
    let mut state = seed | 1;
    (0..len)
        .map(|_| {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            (state >> 24) as u8
        })
        .collect()
}
