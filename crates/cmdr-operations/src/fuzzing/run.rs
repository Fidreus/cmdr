//! Runs a [`Program`] end to end: one paused `current_thread` runtime, an
//! engine of its own on it, the world built, then each step through the same
//! managed start a click reaches, waited on until it settles and its cleanups
//! are done. What it returns ([`Ran`]) is everything a replay compares. Why each
//! choice holds determinism: `DETAILS.md` § "Determinism".

use std::collections::HashSet;
use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};
use std::sync::{Arc, Mutex};
use std::thread::ThreadId;
use std::time::Duration;

use cmdr_fs::app_path::{AppPathBuf, PathArithmetic};
use cmdr_fs::ignore_poison::IgnorePoison;
use cmdr_fs::staging::is_cmdr_scratch_name;
use cmdr_fs::volume::Volume;
use cmdr_fs::volume::host::VolumeHost;
use cmdr_operation_log::types::{Initiator, OperationId};
use serde::Serialize;
use serde_json::Value;
use tokio::sync::watch;

use super::judge::{self, Tamper, Terminal};
use super::personality::SideStack;
use super::program::{InterruptKind, Preview, Program, Step, StepKind};
use super::scripted_volume::{Call, CallTrace};
use super::world::{self, Sides, app};
use crate::Operations;
use crate::conflict_slot::ArmedConflict;
use crate::host::OperationEventSink;
use crate::testing::TestOperations;
use crate::transfer::volume::messages::{NEVER_SETTLED, SETTLED_TWICE};
use crate::transfer::volume::{Judged, ProgramWatch, StepAct, Transfer, assert_step_was_safe};
use crate::types::{
    ConflictInfo, ConflictResolution, DryRunResult, LockedSourcesAnswer, ScanProgressEvent, SourcesGoneNext,
    VolumeCopyConfig, WriteCancelledEvent, WriteCompleteEvent, WriteConflictResolvedEvent, WriteErrorEvent,
    WriteLockedSourcesEvent, WriteOperationConfig, WriteOperationError, WriteProgressEvent, WriteSettledEvent,
    WriteSourceItemDoneEvent, WriteSourcesGoneEvent,
};

/// How long a settle wait lasts in virtual time. Under the paused clock a
/// wedged operation leaves the runtime idle, so the clock jumps here at once
/// and the wait fails instead of hanging the fuzzer's unit.
const SETTLE_TIMEOUT: Duration = Duration::from_secs(60 * 60);

/// The bytes the fuzz build seeds tokio's RNG with, so `select!`'s branch
/// order is the same on every run of an input.
#[cfg(tokio_unstable)]
const TOKIO_RNG_SEED: &[u8] = b"cmdr-write-sequences";

// A `write_sequences` fuzz build that lost `--cfg tokio_unstable` would run
// with an unseeded `select!` and report nondeterminism as findings.
#[cfg(all(fuzzing, not(tokio_unstable)))]
compile_error!("the write_sequences fuzz build needs RUSTFLAGS='--cfg tokio_unstable' (fuzzing/DETAILS.md)");

/// What one program did.
#[derive(Debug)]
pub(crate) struct Ran {
    /// Every volume call both sides took, in order.
    pub(crate) calls: Vec<Call>,
    /// The calls that ran on neither the runtime's thread nor its blocking
    /// pool: work off the runtime, which the paused clock doesn't wait for.
    pub(crate) off_runtime: Vec<Call>,
    /// One record per step, in order.
    pub(crate) steps: Vec<StepRecord>,
    /// A hash of [`transcript`](Self::transcript).
    #[cfg_attr(
        not(tokio_unstable),
        expect(
            dead_code,
            reason = "only the seeded build compares digests (`DETAILS.md` § \"Determinism\")"
        )
    )]
    pub(crate) digest: u64,
    /// The calls, the events, and the final state, one line each, every uuid
    /// canonicalized: what the digest hashes, and what a mismatch is read in.
    #[cfg_attr(
        not(tokio_unstable),
        expect(
            dead_code,
            reason = "only the seeded build compares digests (`DETAILS.md` § \"Determinism\")"
        )
    )]
    pub(crate) transcript: Vec<String>,
}

/// One step, as it ran.
#[derive(Debug)]
pub(crate) struct StepRecord {
    /// The step's operands as they resolved against the state before it.
    pub(crate) resolved: String,
    /// What came of it.
    pub(crate) outcome: StepOutcome,
    /// What happened to its interrupt.
    pub(crate) interrupt: InterruptFate,
    /// Parts of the step the harness doesn't build yet, run as if absent.
    pub(crate) unbuilt: Vec<&'static str>,
    /// What the step asked for, as the oracle judges it (`None`: nothing ran).
    pub(crate) act: Option<StepAct>,
    /// The operation's terminal event.
    pub(crate) terminal: Option<Terminal>,
    /// What the oracle made of it.
    pub(crate) judged: Judged,
}

/// How a step ended.
#[derive(Debug)]
pub(crate) enum StepOutcome {
    /// An operation started and settled.
    Settled,
    /// The start refused before any operation existed.
    Refused(WriteOperationError),
    /// Nothing to act on (no source to pick, no file to touch).
    NothingToDo,
    /// An outside writer changed a file.
    Touched,
    /// A step kind the harness doesn't build yet: nothing ran.
    NotBuilt,
}

/// What became of a step's interrupt.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum InterruptFate {
    /// The step drew none.
    NoneDrawn,
    /// It drew one the harness doesn't fire yet; the step ran uninterrupted.
    NotBuilt,
}

/// Runs `program` on a fresh paused runtime and engine, judging every step.
pub(crate) fn run_program(program: &Program) -> Ran {
    run_program_tampered(program, None)
}

/// [`run_program`], with the world broken by hand after one step settles, so
/// a cell can prove a clause fires on a real run.
pub(crate) fn run_program_tampered(program: &Program, tamper: Option<&Tamper>) -> Ran {
    // Two temps of one name list by their uuids: ordered, they list in mint order.
    cmdr_fs::staging::mint_scratch_uuids_in_order();
    let pool_threads: Arc<Mutex<HashSet<ThreadId>>> = Arc::default();
    let mut builder = tokio::runtime::Builder::new_current_thread();
    builder.enable_all().start_paused(true).on_thread_start({
        let pool_threads = Arc::clone(&pool_threads);
        move || {
            pool_threads.lock_ignore_poison().insert(std::thread::current().id());
        }
    });
    #[cfg(tokio_unstable)]
    builder.rng_seed(tokio::runtime::RngSeed::from_bytes(TOKIO_RNG_SEED));
    let runtime = builder.build().expect("a current-thread runtime");
    let (calls, steps, transcript) = runtime.block_on(run(program, tamper));
    drop(runtime);
    let runtime_thread = std::thread::current().id();
    let pool_threads = pool_threads.lock_ignore_poison();
    let off_runtime = calls
        .iter()
        .filter(|call| call.thread != runtime_thread && !pool_threads.contains(&call.thread))
        .cloned()
        .collect();
    Ran {
        calls,
        off_runtime,
        steps,
        digest: digest(&transcript),
        transcript,
    }
}

/// The program on the current runtime.
async fn run(program: &Program, tamper: Option<&Tamper>) -> (Vec<Call>, Vec<StepRecord>, Vec<String>) {
    let engine = TestOperations::with(|builder| {
        builder
            .volume_host(VolumeHost::builder().runtime(tokio::runtime::Handle::current()).build())
            .barrier_interval(program.world.barriers.interval())
    });
    let trace = Arc::new(CallTrace::default());
    let sides = world::build(&program.world, &trace).await;
    for (side, stack) in sides.all() {
        engine
            .volumes()
            .register(sides.id(side), Arc::clone(&stack.volume) as Arc<dyn Volume>);
    }
    let log = Arc::new(EventLog::default());
    let mut sinks = Vec::new();
    let mut steps = Vec::new();
    let mut touches = 0u8;
    let leniency = judge::leniency(&program.world, &sides);
    let mut before = judge::snapshot(&sides).await;
    let mut watch = ProgramWatch::new(before.clone());
    for (at, step) in program.steps.iter().enumerate() {
        let mut ctx = StepContext {
            engine: &engine,
            sides: &sides,
            log: &log,
            sinks: &mut sinks,
        };
        let mut record = match step.kind {
            StepKind::Copy | StepKind::Move => ctx.transfer(step).await,
            StepKind::Delete => ctx.delete(step).await,
            StepKind::Touch => {
                touches = touches.wrapping_add(1);
                touch(&sides, &program.world, step, touches)
            }
            StepKind::CopyIntoZip
            | StepKind::MoveIntoZip
            | StepKind::CopyOutOfZip
            | StepKind::MoveOutOfZip
            | StepKind::ZipEdit => record(
                format!("{:?}", step.kind),
                StepOutcome::NotBuilt,
                step,
                vec!["zip steps"],
            ),
        };
        if let Some(tamper) = tamper.filter(|tamper| tamper.after_step == at) {
            tamper.apply(&sides).await;
        }
        let after = judge::snapshot(&sides).await;
        if let Some(act) = &record.act {
            record.judged = assert_step_was_safe(
                &before,
                &after,
                act,
                Terminal::outcome(record.terminal.as_ref()),
                &leniency,
            );
            watch.observe(&record.judged);
        }
        before = after;
        steps.push(record);
    }
    watch.assert_nothing_lost(&before);
    // A second settle may come late (a guard dropped after the cleanups), so
    // every step is checked again once the whole program is done.
    for sink in &sinks {
        assert!(sink.settles() <= 1, "{SETTLED_TWICE}");
    }
    let calls = trace.calls();
    let transcript = transcript(&calls, &log, &sides).await;
    (calls, steps, transcript)
}

/// What a step reaches while it runs.
struct StepContext<'a> {
    engine: &'a TestOperations,
    sides: &'a Sides,
    log: &'a Arc<EventLog>,
    sinks: &'a mut Vec<Arc<StepSink>>,
}

impl StepContext<'_> {
    /// A copy or move from the step's side to a folder on the other.
    async fn transfer(&mut self, step: &Step) -> StepRecord {
        let from = step.side;
        let to = self.sides.other(from);
        let sources = pick_sources(self.sides.get(from), step.sources);
        let folders = folders(self.sides.get(to));
        let dest = folders[usize::from(step.to) % folders.len()].clone();
        let dest_folder = dest.clone();
        let mut unbuilt = Vec::new();
        if step.preview != Preview::Miss {
            unbuilt.push("preview cache");
        }
        let resolved = format!(
            "{:?} {} {sources:?} -> {} {dest}, {:?}",
            step.kind,
            self.sides.id(from),
            self.sides.id(to),
            step.policy
        );
        if sources.is_empty() {
            return record(resolved, StepOutcome::NothingToDo, step, unbuilt);
        }
        let sink = self.sink(step);
        let config = VolumeCopyConfig {
            progress_interval_ms: 0,
            conflict_resolution: step.policy,
            ..VolumeCopyConfig::default()
        };
        let events = Arc::clone(&sink) as Arc<dyn OperationEventSink>;
        let (source_id, dest_id) = (self.sides.id(from).to_owned(), self.sides.id(to).to_owned());
        let paths = sources.clone();
        let started = if step.kind == StepKind::Move {
            self.engine
                .start_volume_move(events, source_id, paths, dest_id, dest, config, Initiator::User, None)
                .await
        } else {
            self.engine
                .start_volume_copy(events, source_id, paths, dest_id, dest, config, Initiator::User, None)
                .await
        };
        let outcome = settle(self.engine, &sink, started).await;
        let act = StepAct::Transfer(Transfer {
            is_move: step.kind == StepKind::Move,
            source_volume: self.sides.id(from).to_owned(),
            sources: sources.iter().map(|path| path.as_str().to_owned()).collect(),
            dest_volume: self.sides.id(to).to_owned(),
            dest_folder: dest_folder.clone(),
            policy: step.policy,
            answer: step.answer,
        });
        ran(record(resolved, outcome, step, unbuilt), act, &sink)
    }

    /// A delete of the step's picks on its side.
    async fn delete(&mut self, step: &Step) -> StepRecord {
        let side = step.side;
        let sources = pick_sources(self.sides.get(side), step.sources);
        let resolved = format!("Delete {} {sources:?}", self.sides.id(side));
        if sources.is_empty() {
            return record(resolved, StepOutcome::NothingToDo, step, Vec::new());
        }
        let sink = self.sink(step);
        let config = WriteOperationConfig {
            progress_interval_ms: 0,
            ..WriteOperationConfig::default()
        };
        let started = self
            .engine
            .delete_files_start(
                Arc::clone(&sink) as Arc<dyn OperationEventSink>,
                sources.clone(),
                config,
                Some(self.sides.id(side).to_owned()),
                Initiator::User,
                None,
            )
            .await;
        let outcome = settle(self.engine, &sink, started).await;
        let act = StepAct::Delete {
            volume: self.sides.id(side).to_owned(),
            targets: sources.iter().map(|path| path.as_str().to_owned()).collect(),
        };
        ran(record(resolved, outcome, step, Vec::new()), act, &sink)
    }

    /// A fresh sink for the step's operation, kept for the end-of-program check.
    fn sink(&mut self, step: &Step) -> Arc<StepSink> {
        let sink = Arc::new(StepSink::new(self.engine, step, Arc::clone(self.log)));
        self.sinks.push(Arc::clone(&sink));
        sink
    }
}

/// An outside writer replaces one file on the step's side.
fn touch(sides: &Sides, world: &super::program::World, step: &Step, n: u8) -> StepRecord {
    let stack = sides.get(step.side);
    let files: Vec<AppPathBuf> = user_entries(stack)
        .into_iter()
        .filter(|(_, is_dir)| !is_dir)
        .map(|(path, _)| path)
        .collect();
    let Some(path) = files.get(usize::from(step.sources) % files.len().max(1)) else {
        return record(
            format!("Touch {} (no file)", sides.id(step.side)),
            StepOutcome::NothingToDo,
            step,
            Vec::new(),
        );
    };
    let (bytes, date) = world::touch(world, n);
    stack.store.replace_file_from_outside(path, bytes, date);
    let mut touched = record(
        format!("Touch {} {}", sides.id(step.side), path.as_str()),
        StepOutcome::Touched,
        step,
        Vec::new(),
    );
    touched.act = Some(StepAct::Touch {
        volume: sides.id(step.side).to_owned(),
        path: path.as_str().to_owned(),
    });
    touched
}

/// `record` for a step whose operation started (or was refused): what it
/// asked for, and the terminal event its sink took.
fn ran(mut record: StepRecord, act: StepAct, sink: &StepSink) -> StepRecord {
    record.act = Some(act);
    record.terminal = sink.terminal();
    record
}

fn record(resolved: String, outcome: StepOutcome, step: &Step, mut unbuilt: Vec<&'static str>) -> StepRecord {
    let interrupt = interrupt_fate(step);
    if interrupt == InterruptFate::NotBuilt {
        unbuilt.push("interrupts");
    }
    StepRecord {
        resolved,
        outcome,
        interrupt,
        unbuilt,
        act: None,
        terminal: None,
        judged: Judged::default(),
    }
}

fn interrupt_fate(step: &Step) -> InterruptFate {
    if step.interrupt.kind == InterruptKind::None {
        InterruptFate::NoneDrawn
    } else {
        InterruptFate::NotBuilt
    }
}

/// Waits for a started operation to settle, then for its background
/// cleanups, and asserts clause 9's two settle arms.
async fn settle(
    engine: &TestOperations,
    sink: &StepSink,
    started: Result<crate::types::WriteOperationStartResult, WriteOperationError>,
) -> StepOutcome {
    if let Err(refusal) = started {
        return StepOutcome::Refused(refusal);
    }
    let mut settles = sink.settles.subscribe();
    let settled = crate::rt::time::timeout(SETTLE_TIMEOUT, settles.wait_for(|count| *count >= 1)).await;
    assert!(matches!(settled, Ok(Ok(_))), "{NEVER_SETTLED}");
    // The settle contract covers a stop's background cleanup and a late
    // landing's recheck: a state read before them reads half a cleanup.
    let cleaned = crate::rt::time::timeout(SETTLE_TIMEOUT, engine.leftover_cleanups_settled()).await;
    assert!(cleaned.is_ok(), "{NEVER_SETTLED}");
    assert!(sink.settles() <= 1, "{SETTLED_TWICE}");
    StepOutcome::Settled
}

/// The side's entries at depth one and two that a person would see (no
/// scratch names), sorted by path, each with whether it's a folder.
fn user_entries(stack: &SideStack) -> Vec<(AppPathBuf, bool)> {
    let mut entries: Vec<(AppPathBuf, bool)> = stack
        .store
        .held_entries()
        .into_iter()
        .filter(|entry| {
            let parts: Vec<&str> = entry.path.trim_start_matches('/').split('/').collect();
            parts.len() <= 2 && !parts.iter().any(|part| is_cmdr_scratch_name(part))
        })
        .map(|entry| (app(&entry.path).to_owned(), entry.is_directory))
        .collect();
    entries.sort();
    entries
}

/// The sources a mask picks: up to three of the side's entries, all in the
/// first pick's folder, as one pane's selection always is. Bit `i` picks entry
/// `i` modulo the count; an empty mask picks the first entry.
fn pick_sources(stack: &SideStack, mask: u8) -> Vec<AppPathBuf> {
    let entries = user_entries(stack);
    if entries.is_empty() {
        return Vec::new();
    }
    let mut picked: Vec<AppPathBuf> = Vec::new();
    for bit in 0..8 {
        if mask & (1 << bit) != 0 {
            let path = &entries[bit % entries.len()].0;
            if !picked.contains(path) {
                picked.push(path.clone());
            }
        }
    }
    if picked.is_empty() {
        picked.push(entries[0].0.clone());
    }
    let parent = picked[0].parent().map(ToOwned::to_owned);
    picked.retain(|path| path.parent().map(ToOwned::to_owned) == parent);
    picked.truncate(3);
    picked
}

/// The side's folders a person can pick as a destination: the root first,
/// then every folder (no scratch names), sorted.
fn folders(stack: &SideStack) -> Vec<String> {
    let mut folders: Vec<String> = stack
        .store
        .held_entries()
        .into_iter()
        .filter(|entry| entry.is_directory && !entry.path.split('/').any(is_cmdr_scratch_name))
        .map(|entry| entry.path)
        .collect();
    folders.sort();
    folders.insert(0, "/".to_owned());
    folders
}

/// Every event a step's operation emitted that a replay compares, as JSON
/// with its timing-only fields left out, in order.
// DEFAULT-OK: an empty log is the truth before the first event.
#[derive(Default)]
struct EventLog {
    events: Mutex<Vec<String>>,
}

impl EventLog {
    fn record(&self, name: &str, payload: &impl Serialize) {
        let payload = without_timing(serde_json::to_value(payload).expect("event payloads serialize"));
        self.events.lock_ignore_poison().push(format!("{name} {payload}"));
    }
}

/// `value` without the keys whose value is a moment, a span, or a rate: those
/// read the real clock, so they differ between two runs that did the same.
fn without_timing(value: Value) -> Value {
    match value {
        Value::Object(map) => Value::Object(
            map.into_iter()
                .filter(|(key, _)| !is_timing_key(key))
                .map(|(key, value)| (key, without_timing(value)))
                .collect(),
        ),
        Value::Array(items) => Value::Array(items.into_iter().map(without_timing).collect()),
        other => other,
    }
}

fn is_timing_key(key: &str) -> bool {
    let lower = key.to_ascii_lowercase();
    ["At", "Ms", "Secs", "Seconds"]
        .iter()
        .any(|suffix| key.ends_with(suffix))
        || ["persecond", "eta", "elapsed", "duration", "bottleneck"]
            .iter()
            // allowed-error-string-match: matches JSON key NAMES in a transcript, not an error or state value.
            .any(|word| lower.contains(word))
}

/// The sink each step's operation emits into: it records what a replay
/// compares, answers every prompt inline (a task that waited for the clock
/// would deadlock a prompt parked on a blocking thread), and counts settles.
struct StepSink {
    /// Weak: an operation's state (and a retained failure) holds its sink, and
    /// a strong engine here would make that a cycle no input ever frees.
    engine: std::sync::Weak<crate::Inner>,
    answer: ConflictResolution,
    apply_to_all: bool,
    log: Arc<EventLog>,
    settles: watch::Sender<usize>,
    /// Every terminal event, in order.
    terminals: Mutex<Vec<Terminal>>,
}

impl StepSink {
    fn new(engine: &Operations, step: &Step, log: Arc<EventLog>) -> Self {
        Self {
            engine: Arc::downgrade(&engine.inner),
            answer: step.answer,
            apply_to_all: step.apply_to_all,
            log,
            settles: watch::Sender::new(0),
            terminals: Mutex::default(),
        }
    }

    fn settles(&self) -> usize {
        *self.settles.borrow()
    }

    /// The first terminal event the operation emitted.
    fn terminal(&self) -> Option<Terminal> {
        self.terminals.lock_ignore_poison().first().cloned()
    }

    /// The engine, while the run still holds it.
    fn engine(&self) -> Option<Operations> {
        self.engine.upgrade().map(|inner| Operations { inner })
    }
}

impl OperationEventSink for StepSink {
    fn emit_progress(&self, event: WriteProgressEvent) {
        self.log.record("write-progress", &event);
    }
    fn emit_complete(&self, event: WriteCompleteEvent) {
        self.log.record("write-complete", &event);
        self.terminals.lock_ignore_poison().push(Terminal::Complete(event));
    }
    fn emit_cancelled(&self, event: WriteCancelledEvent) {
        self.log.record("write-cancelled", &event);
        self.terminals.lock_ignore_poison().push(Terminal::Cancelled(event));
    }
    fn emit_error(&self, event: WriteErrorEvent) {
        self.log.record("write-error", &event);
        self.terminals.lock_ignore_poison().push(Terminal::Failed(event));
    }
    fn emit_conflict(&self, event: ArmedConflict) {
        let event = event.into_event();
        self.log.record("write-conflict", &event);
        if let Some(engine) = self.engine() {
            let _ = engine.resolve_write_conflict(
                &OperationId::from(event.operation_id),
                event.conflict_id,
                self.answer,
                self.apply_to_all,
            );
        }
    }
    fn emit_conflict_resolved(&self, _event: WriteConflictResolvedEvent) {}
    fn emit_source_item_done(&self, _event: WriteSourceItemDoneEvent) {}
    fn emit_sources_gone(&self, event: WriteSourcesGoneEvent) {
        self.log.record("write-sources-gone", &event);
        if let (SourcesGoneNext::AwaitingAnswer, Some(engine)) = (&event.next, self.engine()) {
            let _ = engine.continue_without_gone_sources(&OperationId::from(event.operation_id));
        }
    }
    fn emit_locked_sources(&self, event: WriteLockedSourcesEvent) {
        self.log.record("write-locked-sources", &event);
        if let Some(engine) = self.engine() {
            let _ =
                engine.answer_locked_sources(&OperationId::from(event.operation_id), LockedSourcesAnswer::MoveAnyway);
        }
    }
    fn emit_scan_progress(&self, _event: ScanProgressEvent) {}
    fn emit_scan_conflict(&self, _conflict: ConflictInfo) {}
    fn emit_dry_run_complete(&self, _result: DryRunResult) {}
    fn emit_settled(&self, event: WriteSettledEvent) {
        self.log.record("write-settled", &event);
        self.settles.send_modify(|count| *count += 1);
    }
}

/// The run's transcript: one line per call (side, method, paths), per event,
/// and per entry of both sides' final trees (with a hash of its bytes), every
/// uuid replaced by its first-seen ordinal, so two equal runs read the same.
async fn transcript(calls: &[Call], log: &EventLog, sides: &Sides) -> Vec<String> {
    let mut uuids = Vec::new();
    let mut lines = Vec::new();
    for call in calls {
        let paths: Vec<&str> = call.paths.iter().map(|path| path.as_str()).collect();
        lines.push(canonical(
            &format!("call {:?} {} {paths:?}", call.side, call.method),
            &mut uuids,
        ));
    }
    for event in log.events.lock_ignore_poison().iter() {
        lines.push(canonical(event, &mut uuids));
    }
    for (side, stack) in sides.all() {
        // Sorted after canonicalizing: two temps of one name sort by their
        // uuids, which differ run to run.
        let mut held = Vec::new();
        for (path, is_dir, size, modified, bytes) in final_state(stack).await {
            let mut hasher = DefaultHasher::new();
            bytes.hash(&mut hasher);
            let line = format!(
                "held {side:?} {path} dir={is_dir} size={size:?} modified={modified:?} bytes={:x}",
                hasher.finish()
            );
            held.push(canonical(&line, &mut uuids));
        }
        held.sort();
        lines.extend(held);
    }
    lines
}

/// A hash of the transcript: equal for two runs that did the same thing.
fn digest(transcript: &[String]) -> u64 {
    let mut hasher = DefaultHasher::new();
    transcript.hash(&mut hasher);
    hasher.finish()
}

/// Every entry the side's store holds, sorted by path: its kind, size, date,
/// and bytes (read from the store, under every wrapper, so it isn't traced).
async fn final_state(stack: &SideStack) -> Vec<(String, bool, Option<u64>, Option<u64>, Vec<u8>)> {
    let mut entries = stack.store.held_entries();
    entries.sort_by(|a, b| a.path.cmp(&b.path));
    let mut state = Vec::new();
    for entry in entries {
        let bytes = if entry.is_directory {
            Vec::new()
        } else {
            read_all(stack, &entry.path).await
        };
        state.push((entry.path, entry.is_directory, entry.size, entry.modified_at, bytes));
    }
    state
}

async fn read_all(stack: &SideStack, path: &str) -> Vec<u8> {
    let mut bytes = Vec::new();
    if let Ok(mut stream) = stack.store.open_read_stream(app(path)).await {
        while let Some(Ok(chunk)) = stream.next_chunk().await {
            bytes.extend_from_slice(&chunk);
        }
    }
    bytes
}

/// `text` with every uuid (8-4-4-4-12 hex) replaced by `<uuid N>`, N its
/// first-seen ordinal in `seen`: scratch names, operation ids, and preview ids
/// are fresh each run, and only their identity across one run is behavior.
fn canonical(text: &str, seen: &mut Vec<String>) -> String {
    const SHAPE: [usize; 5] = [8, 4, 4, 4, 12];
    const LEN: usize = 36;
    let bytes = text.as_bytes();
    let is_uuid_at = |at: usize| {
        let Some(window) = bytes.get(at..at + LEN) else {
            return false;
        };
        let mut offset = 0;
        SHAPE.iter().enumerate().all(|(group, &len)| {
            let hex = window[offset..offset + len].iter().all(u8::is_ascii_hexdigit);
            offset += len;
            let dash = group == SHAPE.len() - 1 || {
                offset += 1;
                window[offset - 1] == b'-'
            };
            hex && dash
        })
    };
    let mut out = String::with_capacity(text.len());
    let mut at = 0;
    while at < bytes.len() {
        if is_uuid_at(at) {
            let uuid = &text[at..at + LEN];
            let ordinal = seen.iter().position(|known| known == uuid).unwrap_or_else(|| {
                seen.push(uuid.to_owned());
                seen.len() - 1
            });
            out.push_str(&format!("<uuid {ordinal}>"));
            at += LEN;
        } else {
            let ch = text[at..].chars().next().expect("a char boundary");
            out.push(ch);
            at += ch.len_utf8();
        }
    }
    out
}

#[cfg(test)]
#[path = "run_tests.rs"]
mod tests;
