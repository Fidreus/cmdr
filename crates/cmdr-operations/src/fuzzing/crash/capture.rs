//! What the volumes and the ledger's log hold at every volume call of an operation: each a state
//! the app could have died in ([`CrashState`]), taken by the [`CrashWatch`] the call trace asks.
//!
//! ❗ A state is a COPY of the stores and the log. Nothing the engine does afterwards reaches it:
//! no cleanup on drop, no task still running, no stream still open, no ledger line, and no
//! `Volume` method somebody adds later.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::thread::ThreadId;

use cmdr_fs::app_path::AppPathBuf;
use cmdr_fs::ignore_poison::IgnorePoison;
use cmdr_fs::staging::is_cmdr_scratch_name;
use cmdr_fs::volume::{HeldImage, InMemoryVolume};

use crate::fuzzing::personality::Row;
use crate::fuzzing::scripted_volume::{Call, CallWatch, Side};
use crate::fuzzing::world::{Sides, SplitMix};
use crate::in_flight_temps::{LogOnDisk, LogTape, recorded_in};
use crate::transfer::volume::KeptNotice;

/// What a write that was cut off has at its target: bytes no whole file holds.
const PARTIAL: &[u8] = b"part|of a write the crash cut off";

/// The calls the engine makes from the blocking pool, reads all: a remote-backed archive reads its parent there
/// (`../scripted_volume.rs::Turnstile`).
const READS_OFF_THE_RUNTIME: &[&str] = &["open_random_reader", "read_range"];

/// When the app died, seen from one call.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Moment {
    /// The call was about to be made.
    Before,
    /// The volume had done part of it: some of a write's bytes, one half of an object store's
    /// rename, the first of a batch's deletes.
    Partway,
    /// The volume had done it, and the engine hadn't heard.
    After,
}

/// Where the app died.
#[derive(Clone, Debug)]
pub(crate) struct CrashPoint {
    /// The call's count within its step.
    pub(crate) call: usize,
    pub(crate) moment: Moment,
    pub(crate) side: Side,
    pub(crate) method: &'static str,
    pub(crate) paths: Vec<AppPathBuf>,
}

impl std::fmt::Display for CrashPoint {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let paths: Vec<_> = self.paths.iter().map(|path| path.wire()).collect();
        write!(
            f,
            "{:?} call {} ({:?} {} {paths:?})",
            self.moment, self.call, self.side, self.method
        )
    }
}

/// Everything that outlives the app at one moment.
#[derive(Clone)]
pub(crate) struct CrashState {
    pub(crate) point: CrashPoint,
    pub(crate) stores: Vec<(Side, HeldImage)>,
    pub(crate) ledger: LogOnDisk,
    /// What the person had been told by then.
    pub(crate) told: Vec<KeptNotice>,
}

impl std::fmt::Debug for CrashState {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("CrashState")
            .field("point", &self.point)
            .finish_non_exhaustive()
    }
}

/// A file that got a person's name, and the call that gave it to it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Landing {
    /// The call's count within its step.
    pub(crate) call: usize,
    pub(crate) side: Side,
    pub(crate) path: AppPathBuf,
    /// It's the file that had this name when the step started, back from where it was set aside.
    pub(crate) is_back: bool,
}

/// What a watch saw of one step.
// DEFAULT-OK: a step that made no call left nothing to see.
#[derive(Debug, Default)]
pub(crate) struct SeenStep {
    pub(crate) states: Vec<CrashState>,
    pub(crate) landings: Vec<Landing>,
}

/// One side as a watch reads it.
pub(crate) struct WatchedSide {
    pub(crate) side: Side,
    pub(crate) store: Arc<InMemoryVolume>,
    pub(crate) row: Row,
}

/// What a watch keeps of the states it sees.
#[derive(Clone, Copy, Debug)]
pub(crate) enum Keep {
    /// Every one that differs from the one before it.
    Every,
    /// This many of those per program, drawn by the seed.
    Drawn { count: usize, seed: u64 },
}

/// What the person has been told so far.
type Told = Box<dyn Fn() -> Vec<KeptNotice> + Send + Sync>;

/// Takes the state at every call while a step runs.
pub(crate) struct CrashWatch {
    sides: Vec<WatchedSide>,
    tape: LogTape,
    told: Told,
    /// The thread the engine's work runs on (`None`: any). A call made on the blocking pool takes no
    /// state once it returns: its place among the runtime's calls would be the wall clock's. So it has
    /// to be a read ([`READS_OFF_THE_RUNTIME`]), which a step's end checks.
    runtime: Option<ThreadId>,
    seen: Mutex<Seen>,
}

struct Seen {
    /// The trace's index of the step's first call, while a step runs.
    step_from: Option<usize>,
    /// The state before the step's first call.
    first: Option<Moments>,
    last: Option<Moments>,
    /// The state before each call that hasn't returned: what it changed shows against that.
    open: HashMap<usize, Moments>,
    kept: Vec<CrashState>,
    landings: Vec<Landing>,
    /// The calls off the runtime that may have changed something.
    missed: Vec<&'static str>,
    draw: Option<Draw>,
}

/// The parts of a state that decide whether it's another one.
#[derive(Clone)]
struct Moments {
    stores: Vec<(Side, HeldImage)>,
    ledger: LogOnDisk,
}

impl Moments {
    fn image(&self, side: Side) -> &HeldImage {
        let mut stores = self.stores.iter();
        let (_, image) = stores.find(|(at, _)| *at == side).expect("a call's side is watched");
        image
    }

    fn is_same_as(&self, other: &Self) -> bool {
        self.ledger == other.ledger
            && self
                .stores
                .iter()
                .zip(&other.stores)
                .all(|((_, now), (_, then))| now.is_same_as(then))
    }
}

/// Reservoir sampling: each state is kept with the same chance, however many come.
struct Draw {
    count: usize,
    rng: SplitMix,
    seen: usize,
}

impl CrashWatch {
    pub(crate) fn new(sides: Vec<WatchedSide>, tape: LogTape, told: Told, keep: Keep) -> Self {
        let draw = match keep {
            Keep::Every => None,
            Keep::Drawn { count, seed } => Some(Draw {
                count,
                rng: SplitMix::new(seed),
                seen: 0,
            }),
        };
        Self {
            sides,
            tape,
            told,
            runtime: None,
            seen: Mutex::new(Seen {
                step_from: None,
                first: None,
                last: None,
                open: HashMap::new(),
                kept: Vec::new(),
                landings: Vec::new(),
                missed: Vec::new(),
                draw,
            }),
        }
    }

    /// Every side of a run, as [`Self::new`] takes them.
    pub(crate) fn sides_of(sides: &Sides, row_of: impl Fn(Side) -> Row) -> Vec<WatchedSide> {
        sides
            .all()
            .into_iter()
            .map(|(side, stack)| WatchedSide {
                side,
                store: Arc::clone(&stack.store),
                row: row_of(side),
            })
            .collect()
    }

    /// Takes no state after a call that wasn't made on this thread.
    pub(crate) fn on_this_thread(mut self) -> Self {
        self.runtime = Some(std::thread::current().id());
        self
    }

    /// A step starts, and its first call will have this index.
    pub(crate) fn step_starts(&self, first_call: usize) {
        let mut seen = self.seen.lock_ignore_poison();
        seen.step_from = Some(first_call);
        seen.first = None;
        seen.last = None;
        seen.open.clear();
    }

    /// The step has ended: what was kept of it.
    pub(crate) fn step_ends(&self) -> SeenStep {
        let mut seen = self.seen.lock_ignore_poison();
        seen.step_from = None;
        assert!(
            seen.missed.is_empty(),
            "calls off the runtime that no state was taken after: {:?}",
            seen.missed
        );
        SeenStep {
            states: std::mem::take(&mut seen.kept),
            landings: std::mem::take(&mut seen.landings),
        }
    }

    fn now(&self) -> Moments {
        Moments {
            stores: self.sides.iter().map(|side| (side.side, side.store.image())).collect(),
            ledger: self.tape.on_disk(),
        }
    }

    fn side(&self, side: Side) -> &WatchedSide {
        self.sides
            .iter()
            .find(|watched| watched.side == side)
            .expect("a call's side is watched")
    }

    /// `state` with `side`'s image changed by `change`; `None` when it changes nothing.
    fn with_image(
        state: &Moments,
        side: Side,
        change: impl FnOnce(&HeldImage) -> Option<HeldImage>,
    ) -> Option<Moments> {
        let mut state = state.clone();
        let (_, image) = state.stores.iter_mut().find(|(at, _)| *at == side)?;
        *image = change(image)?;
        Some(state)
    }

    /// Where `call` writes a file's bytes, `None` for a call that writes none, or that shows them
    /// only once they're all there.
    fn writes_to<'a>(&self, call: &'a Call) -> Option<&'a AppPathBuf> {
        let target = match call.method {
            "write_from_stream"
            | "write_and_land"
            | "write_giving_access"
            | "continue_write_from_stream"
            | "write_at_offset" => call.paths.first()?,
            "copy_within" | "copy_on_server" => call.paths.get(1)?,
            _ => return None,
        };
        (!self.side(call.side).row.publishes_whole).then_some(target)
    }

    /// The state a write to a free name is in once some of its bytes are there.
    fn partway_through_a_write(&self, call: &Call, before: &Moments) -> Option<Moments> {
        let target = self.writes_to(call)?;
        Self::with_image(before, call.side, |image| image.with_file(target, PARTIAL.to_vec()))
    }

    /// The state a write over a file that was there is in once some of its bytes are. ❗ Known only
    /// once the call is done: a volume that turned the write down has touched nothing.
    fn partway_through_an_overwrite(&self, call: &Call, before: &Moments, after: &Moments) -> Option<Moments> {
        let target = self.writes_to(call)?;
        if !after
            .image(call.side)
            .has_a_new_file_at(before.image(call.side), target)
        {
            return None;
        }
        Self::with_image(before, call.side, |image| {
            image.with_file_overwritten(target, PARTIAL.to_vec())
        })
    }

    /// The state a call that's done is in once half of it is: an object store's rename has copied
    /// and not deleted, a batch has deleted its first ones.
    fn partway_through_a_removal(&self, call: &Call, before: &Moments, after: &Moments) -> Option<Moments> {
        let (then, now) = (before.image(call.side), after.image(call.side));
        let stayed: Vec<&AppPathBuf> = match call.method {
            "rename" if self.side(call.side).row.object_store_renames => call.paths.first().into_iter().collect(),
            "delete_files" => call.paths[call.paths.len().div_ceil(2)..].iter().collect(),
            _ => return None,
        };
        let stayed: Vec<_> = stayed
            .into_iter()
            .filter(|path| then.holds(path) && !now.holds(path))
            .collect();
        if stayed.is_empty() {
            return None;
        }
        Self::with_image(after, call.side, |image| {
            Some(
                stayed
                    .into_iter()
                    .fold(image.clone(), |image, path| image.still_holding(then, path)),
            )
        })
    }

    /// The person's name `call` gave a file to, `None` for a call that did no such thing.
    fn landed(call: &Call, before: &Moments, after: &Moments) -> Option<AppPathBuf> {
        let (then, now) = (before.image(call.side), after.image(call.side));
        let is_new = |path: &&AppPathBuf| {
            let is_scratch = path.wire().split('/').any(is_cmdr_scratch_name);
            !is_scratch && now.has_a_new_file_at(then, path)
        };
        call.paths.iter().find(is_new).cloned()
    }

    fn keep(&self, seen: &mut Seen, at: usize, moment: Moment, call: &Call, state: Moments) {
        let state = CrashState {
            point: CrashPoint {
                call: at,
                moment,
                side: call.side,
                method: call.method,
                paths: call.paths.clone(),
            },
            stores: state.stores,
            ledger: state.ledger,
            told: (self.told)(),
        };
        let Some(draw) = &mut seen.draw else {
            return seen.kept.push(state);
        };
        draw.seen += 1;
        if seen.kept.len() < draw.count {
            seen.kept.push(state);
        } else {
            let bound = u64::try_from(draw.seen).expect("a small count");
            let slot = usize::try_from(draw.rng.below(bound)).expect("an index");
            if let Some(kept) = seen.kept.get_mut(slot) {
                *kept = state;
            }
        }
    }

    /// Keeps `state` unless it's the one kept last.
    fn keep_if_new(&self, seen: &mut Seen, at: usize, moment: Moment, call: &Call, state: Moments) {
        if seen.last.as_ref().is_some_and(|last| last.is_same_as(&state)) {
            return;
        }
        seen.last = Some(state.clone());
        self.keep(seen, at, moment, call, state);
    }
}

impl CallWatch for CrashWatch {
    fn before(&self, index: usize, call: &Call) {
        let mut seen = self.seen.lock_ignore_poison();
        let Some(from) = seen.step_from else { return };
        let at = index - from;
        let state = self.now();
        seen.first.get_or_insert_with(|| state.clone());
        seen.open.insert(index, state.clone());
        let partway = self.partway_through_a_write(call, &state);
        self.keep_if_new(&mut seen, at, Moment::Before, call, state);
        if let Some(partway) = partway {
            self.keep(&mut seen, at, Moment::Partway, call, partway);
        }
    }

    fn after(&self, index: usize, call: &Call) {
        if self
            .runtime
            .is_some_and(|runtime| runtime != std::thread::current().id())
        {
            if !READS_OFF_THE_RUNTIME.contains(&call.method) {
                self.seen.lock_ignore_poison().missed.push(call.method);
            }
            return;
        }
        let mut seen = self.seen.lock_ignore_poison();
        let Some(from) = seen.step_from else { return };
        // A call of an earlier step's that ended late.
        let Some(at) = index.checked_sub(from) else { return };
        let state = self.now();
        if let Some(before) = seen.open.remove(&index) {
            let partway = self
                .partway_through_an_overwrite(call, &before, &state)
                .or_else(|| self.partway_through_a_removal(call, &before, &state));
            if let Some(partway) = partway {
                self.keep(&mut seen, at, Moment::Partway, call, partway);
            }
            let landed = Self::landed(call, &before, &state);
            let landing = landed.map(|path| Landing {
                call: at,
                side: call.side,
                is_back: seen.first.as_ref().is_some_and(|first| {
                    let first = first.image(call.side);
                    first.holds(&path) && !state.image(call.side).has_a_new_file_at(first, &path)
                }),
                path,
            });
            seen.landings.extend(landing);
        }
        self.keep_if_new(&mut seen, at, Moment::After, call, state);
    }
}

impl CrashState {
    /// The log as the crash may have left it: with the queued lines written, and, where they matter
    /// to a sweep, without them.
    pub(crate) fn ledgers(&self) -> Vec<(LedgerLeft, &[u8])> {
        let (whole, without) = (&self.ledger.whole, &self.ledger.without_the_queue);
        let mut ledgers = vec![(LedgerLeft::Whole, whole.as_slice())];
        if whole != without && recorded_in(whole) != recorded_in(without) {
            ledgers.push((LedgerLeft::WithoutTheQueue, without.as_slice()));
        }
        ledgers
    }
}

/// Which lines a crash left in the log.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum LedgerLeft {
    /// All that were queued.
    Whole,
    /// Up to the last one somebody waited for.
    WithoutTheQueue,
}
