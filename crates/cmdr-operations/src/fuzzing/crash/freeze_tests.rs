//! ❗ The proof the crash points rest on: from the moment the app died, nothing of the old engine
//! reaches what the next launch finds, neither the volumes nor the ledger folder.

use std::collections::BTreeMap;
use std::ops::ControlFlow;
use std::pin::Pin;
use std::sync::{Arc, Mutex};

use cmdr_fs::app_path;
use cmdr_fs::ignore_poison::IgnorePoison;
use cmdr_fs::staging::{is_aside_in_flight, is_cmdr_scratch_name, is_staging_temp_in_flight};
use cmdr_fs::volume::host::VolumeHost;
use cmdr_fs::volume::{InMemoryVolume, StreamLength, Volume, VolumeError, VolumeId, VolumeReadStream, WriteMode};
use cmdr_operation_log::types::Initiator;
use futures_util::FutureExt;

use super::capture::{CrashState, CrashWatch, Keep, Moment, WatchedSide};
use super::recover::Launches;
use crate::fuzzing::personality::{Backend, Pair};
use crate::fuzzing::picks::user_entries;
use crate::fuzzing::program::Layout;
use crate::fuzzing::run::run_program_keeping_crashes;
use crate::fuzzing::scripted_volume::{Call, CallTrace, CallWatch, ScriptedVolume, Side};
use crate::fuzzing::seeds::{SEEDS, world};
use crate::fuzzing::world::{self as trees, app};
use crate::host::OperationEventSink;
use crate::in_flight_temps::{LogOnDisk, LogTape};
use crate::testing::TestOperations;
use crate::types::{ConflictResolution, VolumeCopyConfig};

/// Every entry of a store with its bytes, read through the store's own reads.
pub(super) type Listing = BTreeMap<String, Option<Vec<u8>>>;

pub(super) fn listing(store: &InMemoryVolume) -> Listing {
    let read = async |path: &str| {
        let mut bytes = Vec::new();
        let mut stream = store.open_read_stream(app(path)).await.expect("a held file opens");
        while let Some(chunk) = stream.next_chunk().await {
            bytes.extend_from_slice(&chunk.expect("a held file reads"));
        }
        bytes
    };
    let entries = store.held_entries().into_iter();
    entries
        .map(|entry| {
            let path = entry.path.wire().into_owned();
            let bytes = (!entry.is_directory).then(|| read(&path).now_or_never().expect("the store answers at once"));
            (path, bytes)
        })
        .collect()
}

/// Writes down what the live stores and the live log hold at each call, on its own, and hands the
/// call on to the watch under test.
struct Witness {
    watch: Arc<CrashWatch>,
    stores: Vec<(Side, Arc<InMemoryVolume>)>,
    tape: LogTape,
    seen: Mutex<BTreeMap<usize, (Vec<Listing>, LogOnDisk)>>,
}

impl Witness {
    fn now(&self) -> (Vec<Listing>, LogOnDisk) {
        let stores = self.stores.iter().map(|(_, store)| listing(store)).collect();
        (stores, self.tape.on_disk())
    }
}

impl CallWatch for Witness {
    fn before(&self, index: usize, call: &Call) {
        self.seen.lock_ignore_poison().insert(index, self.now());
        self.watch.before(index, call);
    }

    fn after(&self, index: usize, call: &Call) {
        self.watch.after(index, call);
    }
}

/// What `launches` would find of `state`.
fn found(launches: &Launches, pair: Pair, state: &CrashState, ledger: &[u8]) -> (Vec<Listing>, Vec<u8>) {
    let (stacks, folder) = launches.before_a_launch(pair, &state.stores, ledger);
    let files: Vec<_> = std::fs::read_dir(folder)
        .expect("the data folder lists")
        .map(|entry| entry.expect("an entry").path())
        .collect();
    let [log] = files.as_slice() else {
        panic!("the data folder holds the ledger alone: {files:?}");
    };
    let stores = stacks.iter().map(|(_, stack)| listing(&stack.store)).collect();
    (stores, std::fs::read(log).expect("the ledger reads"))
}

/// An Overwrite of three files through an aside, side by side, runs to its end with its cleanups.
/// Every state taken on the way is then still what the volumes and the log held at that call.
#[test]
fn what_the_next_launch_finds_is_what_was_there_when_the_app_died() {
    let pair = Pair::normalize(Backend::Mtp as u16, Backend::Sftp as u16 | 0b11 << 3, false);
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .expect("a current-thread runtime");
    let (states, witness) = runtime.block_on(async {
        let host = VolumeHost::builder().runtime(tokio::runtime::Handle::current()).build();
        let engine = TestOperations::with(|builder| builder.volume_host(host.clone()));
        let tape = LogTape::default();
        engine.keep_ledger_on(tape.clone());
        let trace = Arc::new(CallTrace::default());
        let sides = trees::build(&world(Layout::Mirrored, pair, 3, 7), &trace, host).await;
        let watched = CrashWatch::sides_of(&sides, |side| pair.personality(side).backend().row());
        let stores = watched
            .iter()
            .map(|side| (side.side, Arc::clone(&side.store)))
            .collect();
        let witness = Arc::new(Witness {
            watch: Arc::new(CrashWatch::new(watched, tape.clone(), Box::new(Vec::new), Keep::Every)),
            stores,
            tape,
            seen: Mutex::default(),
        });
        trace.watch_with(Arc::clone(&witness) as Arc<dyn CallWatch>);
        witness.watch.step_starts(0);
        let ids = [Side::A, Side::B].map(|side| VolumeId::from_wire(sides.id(side)));
        for (side, id) in [Side::A, Side::B].into_iter().zip(&ids) {
            let volume = Arc::clone(&sides.get(side).volume) as Arc<dyn Volume>;
            engine.volumes().register(id, volume);
        }
        let sources: Vec<_> = user_entries(sides.get(Side::A))
            .into_iter()
            .filter(|(path, _)| path.wire().matches('/').count() == 1 && *path.wire() != *"/inbox")
            .map(|(path, _)| path)
            .collect();
        let sink = Arc::new(crate::event_sinks::CollectorEventSink::new());
        let [from, to] = ids;
        engine
            .start_volume_copy(
                Arc::clone(&sink) as Arc<dyn OperationEventSink>,
                from,
                sources,
                to,
                "/".to_owned(),
                VolumeCopyConfig {
                    conflict_resolution: ConflictResolution::Overwrite,
                    ..VolumeCopyConfig::default()
                },
                Initiator::User,
                None,
            )
            .await
            .expect("the copy starts");
        cmdr_fs::testing::wait_until_async(std::time::Duration::from_secs(20), "the copy to settle", || {
            !sink.settled.lock_ignore_poison().is_empty()
        })
        .await;
        engine.leftover_cleanups_settled().await;
        (witness.watch.step_ends().states, witness)
    });

    let launches = Launches::new();
    let seen = witness.seen.lock_ignore_poison();
    let end = witness.now();
    let (mut compared, mut moved_on) = (0, 0);
    for state in states.iter().filter(|state| state.point.moment == Moment::Before) {
        let (stores, ledger) = &seen[&state.point.call];
        for ledger in [&ledger.whole, &ledger.without_the_queue] {
            let found = found(&launches, pair, state, ledger);
            assert_eq!((stores, ledger), (&found.0, &found.1), "{}", state.point);
        }
        assert_eq!(state.ledger, *ledger, "{}", state.point);
        compared += 1;
        moved_on += usize::from(*stores != end.0 || *ledger != end.1);
    }
    assert!(compared >= 6, "compared {compared}");
    assert!(
        moved_on >= 5,
        "the old engine went on after all but the last: {moved_on}"
    );
}

/// A read that gives one chunk, then waits for the test before the next.
pub(super) struct HeldRead {
    chunks: std::vec::IntoIter<Vec<u8>>,
    go_on: Option<tokio::sync::oneshot::Receiver<()>>,
}

impl HeldRead {
    /// One that waits for nobody.
    pub(super) fn of(chunks: Vec<Vec<u8>>) -> Self {
        Self {
            chunks: chunks.into_iter(),
            go_on: None,
        }
    }
}

impl VolumeReadStream for HeldRead {
    fn next_chunk(&mut self) -> Pin<Box<dyn Future<Output = Option<Result<Vec<u8>, VolumeError>>> + Send + '_>> {
        Box::pin(async {
            if self.chunks.len() == 1
                && let Some(go_on) = self.go_on.take()
            {
                go_on.await.expect("the test says when");
            }
            self.chunks.next().map(Ok)
        })
    }

    fn total_size(&self) -> StreamLength {
        StreamLength::Known(6)
    }

    fn bytes_read(&self) -> u64 {
        0
    }

    fn modified_at(&self) -> Option<std::time::SystemTime> {
        None
    }
}

/// Deletes a file when it's dropped, as a cleanup would.
struct TakesAway(Arc<ScriptedVolume>);

impl Drop for TakesAway {
    fn drop(&mut self) {
        let deleted = self.0.delete(app_path!("/kept.txt")).now_or_never();
        assert!(matches!(deleted, Some(Ok(()))), "the drop did reach the old volume");
    }
}

/// Every way the old engine could still change something once the app is dead: a write that was open,
/// a cleanup on drop, a task still running, one on another thread, and a ledger line.
#[tokio::test]
async fn no_late_act_of_the_old_engine_reaches_a_state() {
    let store = Arc::new(InMemoryVolume::new(trees::SIDE_A_ID));
    store.create_file(app_path!("/kept.txt"), b"kept").await.expect("file");
    let tape = LogTape::default();
    let engine = TestOperations::new();
    engine.keep_ledger_on(tape.clone());
    let sides = vec![WatchedSide {
        side: Side::A,
        store: Arc::clone(&store),
        row: Backend::Smb.row(),
    }];
    let watch = Arc::new(CrashWatch::new(sides, tape.clone(), Box::new(Vec::new), Keep::Every));
    let trace = Arc::new(CallTrace::default());
    trace.watch_with(Arc::clone(&watch) as Arc<dyn CallWatch>);
    let volume = ScriptedVolume::wrap(Arc::clone(&store) as Arc<dyn Volume>, Side::A, trace);

    // A write is under way.
    watch.step_starts(0);
    let (go_on, held) = tokio::sync::oneshot::channel();
    let writer = Arc::clone(&volume);
    let write = tokio::spawn(async move {
        let stream = HeldRead {
            chunks: vec![b"one".to_vec(), b"two".to_vec()].into_iter(),
            go_on: Some(held),
        };
        let on = |_| ControlFlow::Continue(());
        let length = StreamLength::Known(6);
        let path = app_path!("/late.txt");
        writer
            .write_from_stream(path, WriteMode::CreateOrReplace, length, Box::new(stream), &on)
            .await
    });
    tokio::task::yield_now().await;
    let cleanup = TakesAway(Arc::clone(&volume));

    // The app dies at this call, where the volume holds what it held before the write: a state that's
    // like the last one is kept once. (`Partway` is the one with some of the write's bytes there.)
    assert!(volume.exists(app_path!("/kept.txt")).await);
    let before = listing(&store);
    let states = watch.step_ends().states;
    let died_in = states.iter().rfind(|state| state.point.moment == Moment::Before);
    let died_in = died_in.expect("a call is a crash point").clone();

    // And the old engine goes on.
    go_on.send(()).expect("the write waits");
    write.await.expect("it runs").expect("the write lands");
    drop(cleanup);
    let another = Arc::clone(&volume);
    std::thread::spawn(move || {
        let made = another
            .create_directory(app_path!("/from another thread"))
            .now_or_never();
        assert!(matches!(made, Some(Ok(()))));
    })
    .join()
    .expect("the thread ends");
    let state = engine.new_state();
    let home = crate::in_flight_temps::VolumeHome::new(&VolumeId::from_wire(trees::SIDE_A_ID));
    let temp = app_path!("/x.txt.cmdr-tmp-00000000-0000-4000-8000-000000000001");
    crate::in_flight_temps::track_temp(&state, Some(home), temp);
    assert!(!tape.on_disk().whole.is_empty());
    let after = listing(&store);
    assert!(after.contains_key("/late.txt") && after.contains_key("/from another thread"));
    assert!(!after.contains_key("/kept.txt"));

    // The next launch finds none of it.
    let pair = Pair::normalize(Backend::Smb as u16, 0, true);
    let (found, log) = std::thread::spawn(move || found(&Launches::new(), pair, &died_in, &died_in.ledger.whole))
        .join()
        .expect("the thread ends");
    assert_eq!(found, [before]);
    assert_eq!(log, b"");
}

/// The next launch knows nothing the dead one knew: by then no scratch name counts as in flight in
/// this process (`cmdr_fs::staging`'s registry, the one thing the engine keeps outside itself that a
/// sweep or a listing could read), and nothing runs on the shared fallback runtime.
#[test]
fn no_knowledge_of_the_dead_app_is_left_in_the_process() {
    let seed = SEEDS
        .iter()
        .find(|seed| seed.name.contains("swaps the original through an aside"));
    let ran = run_program_keeping_crashes(&(seed.expect("the seed").program)(), Keep::Every);
    let mut scratch = 0;
    for call in &ran.calls {
        for name in call.paths.iter().flat_map(|path| {
            let path = path.wire().into_owned();
            path.split('/').map(str::to_owned).collect::<Vec<_>>()
        }) {
            scratch += usize::from(is_cmdr_scratch_name(&name));
            assert!(
                !is_staging_temp_in_flight(&name) && !is_aside_in_flight(&name),
                "{name}"
            );
        }
    }
    assert!(scratch > 0, "the program made scratch files");
    assert!(!cmdr_fs::volume::host::runtime::fallback_runtime_built());
}
