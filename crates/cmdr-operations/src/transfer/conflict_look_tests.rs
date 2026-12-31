//! A clash question holds for the item it showed. Something saved under the name while the question is
//! open is another item, so an Overwrite for the first one asks again and replaces nothing.
//!
//! Every case runs a whole transfer, on the local disk and between volumes, copying and moving: the
//! two engines resolve a clash each in their own code (`../conflict.rs`, `volume/conflict.rs`).

use std::future::Future;
use std::path::PathBuf;
use std::pin::Pin;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime};

use cmdr_fs::app_path::{AppPath, AppPathBuf};
use cmdr_fs::entry::FileEntry;
use cmdr_fs::ignore_poison::IgnorePoison;
use cmdr_fs::testing::{TestDir, wait_until};
use cmdr_fs::volume::{EntryKind, InMemoryVolume, Volume, VolumeError};
use cmdr_operation_log::types::OperationId;
use futures_util::FutureExt;

use super::conflict_responder_test_support::ConflictResponderSink;
use super::copy::copy_files_with_progress_inner;
use super::move_op::{move_files_with_progress_inner, move_to_another_disk};
use super::outage_volume_test_support::OutageVolume;
use super::volume::{copy_volumes_with_progress, move_volumes_with_progress, move_within_same_volume_with_progress};
use crate::testing::TestOperations;
use crate::types::ConflictResolution::{Overwrite, OverwriteOlder, OverwriteSmaller, Rename, Skip, Stop};
use crate::types::{ConflictResolution, VolumeCopyConfig, WriteConflictEvent, WriteOperationConfig};

const OPERATION: &str = "op-conflict-look";
const PATIENCE: Duration = Duration::from_secs(20);

/// What the transfer brings, at 2,000,000 s.
const INCOMING: &[u8] = b"the incoming bytes";
/// What the first question shows: smaller and older than [`INCOMING`].
const SHOWN: &[u8] = b"shown";
/// What's saved while a question is open: bigger and newer than [`INCOMING`].
const SAVED: &[u8] = b"somebody saved this while the question was open";
const SAVED_LATER: &[u8] = b"and somebody saved this one while the second question was open";

/// Which engine carries the files.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Way {
    LocalCopy,
    LocalMove,
    /// A move to another disk: copied beside the destination first, and asked about as it lands.
    LocalMoveAcross,
    VolumeCopy,
    VolumeMove,
    MoveInOneVolume,
}

const VOLUME_WAYS: [Way; 3] = [Way::VolumeCopy, Way::VolumeMove, Way::MoveInOneVolume];

const WAYS: [Way; 6] = [
    Way::LocalCopy,
    Way::LocalMove,
    Way::LocalMoveAcross,
    Way::VolumeCopy,
    Way::VolumeMove,
    Way::MoveInOneVolume,
];

/// The two folders of a transfer, `src` and `dst`.
#[derive(Clone)]
enum Place {
    Disk(Arc<TestDir>),
    Volumes {
        source: Arc<InMemoryVolume>,
        destination: Arc<InMemoryVolume>,
    },
}

impl Place {
    async fn new(way: Way) -> Self {
        match way {
            Way::LocalCopy | Way::LocalMove | Way::LocalMoveAcross => {
                let dir = TestDir::new(&format!("conflict_look_{}", uuid::Uuid::new_v4()));
                std::fs::create_dir(dir.join("src")).unwrap();
                std::fs::create_dir(dir.join("dst")).unwrap();
                Self::Disk(Arc::new(dir))
            }
            Way::VolumeCopy | Way::VolumeMove | Way::MoveInOneVolume => {
                let volume = |name: &str| Arc::new(InMemoryVolume::new(name).with_space_info(10_000_000, 10_000_000));
                let source = volume("source");
                let destination = match way {
                    Way::MoveInOneVolume => Arc::clone(&source),
                    _ => volume("destination"),
                };
                source.create_directory(&app("/src")).await.unwrap();
                destination.create_directory(&app("/dst")).await.unwrap();
                Self::Volumes { source, destination }
            }
        }
    }

    /// Saves `bytes` at `path` (`src/…` or `dst/…`), over whatever is there. Sync, since a prompt is
    /// answered from inside a sink.
    fn save(&self, path: &str, bytes: &[u8], modified: u64) {
        match self {
            Self::Disk(dir) => {
                let path = dir.join(path);
                std::fs::write(&path, bytes).unwrap();
                let file = std::fs::File::options().write(true).open(&path).unwrap();
                file.set_modified(SystemTime::UNIX_EPOCH + Duration::from_secs(modified))
                    .unwrap();
            }
            Self::Volumes { .. } => {
                let (volume, path) = (self.volume_of(path), format!("/{path}"));
                let _ = volume.delete(&app(&path)).now_or_never().expect("no waiting");
                let made = volume.create_file(&app(&path), bytes).now_or_never();
                made.expect("no waiting").unwrap();
                volume.set_modified_at(&app(&path), Some(modified));
            }
        }
    }

    /// Puts a folder with a file in it where the file `path` was.
    fn save_a_folder(&self, path: &str) {
        match self {
            Self::Disk(dir) => std::fs::remove_file(dir.join(path)).unwrap(),
            Self::Volumes { .. } => {
                let gone = self.volume_of(path).delete(&app(&format!("/{path}"))).now_or_never();
                gone.expect("no waiting").unwrap();
            }
        }
        self.make_a_folder(path);
        self.save(&format!("{path}/inside.txt"), SAVED, 3_000_000);
    }

    /// Takes away the file at `path`, or the folder, with what a move staged in it.
    fn remove(&self, path: &str) {
        match self {
            Self::Disk(dir) => {
                let path = dir.join(path);
                let gone = if path.is_dir() {
                    std::fs::remove_dir_all(&path)
                } else {
                    std::fs::remove_file(&path)
                };
                gone.unwrap();
            }
            Self::Volumes { .. } => {
                let gone = self.volume_of(path).delete(&app(&format!("/{path}"))).now_or_never();
                gone.expect("no waiting").unwrap();
            }
        }
    }

    fn make_a_folder(&self, path: &str) {
        match self {
            Self::Disk(dir) => std::fs::create_dir(dir.join(path)).unwrap(),
            Self::Volumes { .. } => {
                let path_there = app(&format!("/{path}"));
                let made = self.volume_of(path).create_directory(&path_there).now_or_never();
                made.expect("no waiting").unwrap();
            }
        }
    }

    async fn read(&self, path: &str) -> Option<Vec<u8>> {
        match self {
            Self::Disk(dir) => std::fs::read(dir.join(path)).ok(),
            Self::Volumes { .. } => {
                let mut stream = self
                    .volume_of(path)
                    .open_read_stream(&app(&format!("/{path}")))
                    .await
                    .ok()?;
                let mut bytes = Vec::new();
                while let Some(chunk) = stream.next_chunk().await {
                    bytes.extend_from_slice(&chunk.unwrap());
                }
                Some(bytes)
            }
        }
    }

    fn volume_of(&self, path: &str) -> &Arc<InMemoryVolume> {
        let Self::Volumes { source, destination } = self else {
            panic!("a disk has no volumes here");
        };
        if path.starts_with("src") { source } else { destination }
    }
}

fn app(path: &str) -> AppPathBuf {
    AppPathBuf::from_wire(path).expect("an app path")
}

/// A transfer that ended.
struct Ran {
    place: Place,
    prompts: Vec<WriteConflictEvent>,
    succeeded: bool,
}

impl Ran {
    /// Which prompts said that the destination changed since the last one.
    fn says_it_changed(&self) -> Vec<bool> {
        self.prompts.iter().map(|prompt| prompt.destination_changed).collect()
    }
}

/// Carries `a.txt`, which meets [`SHOWN`], and `z.txt`, which meets nothing, asking about each clash.
/// A prompt past the last of `answers` cancels.
/// `while_asked` runs as each prompt goes out, with how many there were before it.
async fn transfer(
    way: Way,
    answers: &[(ConflictResolution, bool)],
    while_asked: impl Fn(&Place, usize) + Send + Sync + 'static,
) -> Ran {
    let place = Place::new(way).await;
    place.save("src/a.txt", INCOMING, 2_000_000);
    place.save("src/z.txt", INCOMING, 2_000_000);
    place.save("dst/a.txt", SHOWN, 1_000_000);
    run(way, place, &["a.txt", "z.txt"], answers, while_asked).await
}

async fn run(
    way: Way,
    place: Place,
    names: &[&str],
    answers: &[(ConflictResolution, bool)],
    while_asked: impl Fn(&Place, usize) + Send + Sync + 'static,
) -> Ran {
    run_through(way, place, names, answers, while_asked, None).await
}

/// [`run`], with `through` in front of the volume the items go to, which holds the same files.
async fn run_through(
    way: Way,
    place: Place,
    names: &[&str],
    answers: &[(ConflictResolution, bool)],
    while_asked: impl Fn(&Place, usize) + Send + Sync + 'static,
    through: Option<Through>,
) -> Ran {
    let engine = TestOperations::new();
    let state = Arc::new(engine.new_operation_state(Duration::ZERO));
    let _registered = engine.register_state(OPERATION, Arc::clone(&state));
    let (asked, there) = (AtomicUsize::new(0), place.clone());
    let (canceler, cancel_once) = (engine.clone(), through.as_ref().and_then(|t| t.cancel_once.clone()));
    let events = Arc::new(
        ConflictResponderSink::scripted(&engine, OPERATION, &state, answers.iter().copied()).on_prompt(move || {
            while_asked(&there, asked.fetch_add(1, Ordering::Relaxed));
            if let Some(once) = cancel_once.clone() {
                let engine = canceler.clone();
                std::thread::spawn(move || {
                    wait_until(PATIENCE, "the moment to cancel", || once());
                    engine.cancel_write_operation(&OperationId::from_wire(OPERATION), false);
                });
            }
        }),
    );
    let id = OperationId::from_wire(OPERATION);
    let config = VolumeCopyConfig {
        conflict_resolution: Stop,
        progress_interval_ms: 0,
        ..VolumeCopyConfig::default()
    };
    let carried = async {
        match &place {
            Place::Disk(dir) => {
                let sources: Vec<PathBuf> = names.iter().map(|name| dir.join("src").join(name)).collect();
                let (destination, events) = (dir.join("dst"), Arc::clone(&events));
                let config = WriteOperationConfig {
                    conflict_resolution: Stop,
                    ..WriteOperationConfig::default()
                };
                let state = Arc::clone(&state);
                let work = move || {
                    let (events, id, sources) = (&*events, &id, sources.as_slice());
                    let carried = match way {
                        Way::LocalMove => {
                            move_files_with_progress_inner(events, id, &state, sources, &destination, &config)
                        }
                        Way::LocalMoveAcross => {
                            move_to_another_disk(events, id, &state, sources, &destination, &config, 0)
                        }
                        _ => copy_files_with_progress_inner(events, id, &state, sources, &destination, &config),
                    };
                    carried.is_ok()
                };
                tokio::task::spawn_blocking(work).await.unwrap()
            }
            Place::Volumes { source, destination } => {
                let sources: Vec<AppPathBuf> = names.iter().map(|name| app(&format!("/src/{name}"))).collect();
                let into = app("/dst");
                let destination = match &through {
                    Some(through) => Arc::clone(&through.volume),
                    None => Arc::clone(destination) as Arc<dyn Volume>,
                };
                let source = match way {
                    Way::MoveInOneVolume => Arc::clone(&destination),
                    _ => Arc::clone(source) as Arc<dyn Volume>,
                };
                let events = events.clone();
                match way {
                    Way::VolumeCopy => {
                        copy_volumes_with_progress(events, &id, &state, source, &sources, destination, &into, &config)
                            .await
                            .is_ok()
                    }
                    Way::VolumeMove => {
                        move_volumes_with_progress(events, &id, &state, source, &sources, destination, &into, &config)
                            .await
                            .is_ok()
                    }
                    _ => move_within_same_volume_with_progress(events, &id, &state, source, &sources, &into, &config)
                        .await
                        .is_ok(),
                }
            }
        }
    };
    let succeeded = tokio::time::timeout(PATIENCE, carried)
        .await
        .unwrap_or_else(|_| panic!("{way:?}: the transfer never ended"));
    let prompts = events.inner.conflicts.lock_ignore_poison().clone();
    Ran {
        place,
        prompts,
        succeeded,
    }
}

/// What stands in front of the destination volume.
struct Through {
    volume: Arc<dyn Volume>,
    /// Cancels the transfer once this holds, from when a question goes out.
    cancel_once: Option<Arc<dyn Fn() -> bool + Send + Sync>>,
}

/// When [`Meddler`] acts.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Moment {
    /// As the resolver asks for the item's type once an answer is in, before it hears.
    TypeAsked,
    /// Once the look at the item has its answer.
    Looked,
}

/// What somebody else does.
type Act = Box<dyn FnOnce() + Send>;

/// A volume somebody else writes to while the resolver acts on an answer.
struct Meddler {
    inner: Arc<InMemoryVolume>,
    moment: Moment,
    /// The clashing item's, at the top or in a folder that merges.
    paths: [&'static str; 2],
    /// What happens at that moment, once, from when a question is up.
    act: Mutex<Option<Act>>,
    armed: Arc<AtomicBool>,
}

impl Meddler {
    fn meddle(&self, moment: Moment, path: &AppPath) {
        if moment == self.moment && self.armed.load(Ordering::SeqCst) && self.paths.contains(&&*path.wire()) {
            let act = self.act.lock_ignore_poison().take();
            if let Some(act) = act {
                act();
            }
        }
    }
}

crate::forward_volume_methods!(impl Volume for Meddler, inner => every_other_method {
    fn as_any(&self) -> &dyn std::any::Any {
        self
    }

    fn entry_kind<'a>(
        &'a self,
        path: &'a AppPath,
    ) -> Pin<Box<dyn Future<Output = Result<EntryKind, VolumeError>> + Send + 'a>> {
        self.meddle(Moment::TypeAsked, path);
        self.inner.entry_kind(path)
    }

    fn fresh_metadata<'a>(
        &'a self,
        path: &'a AppPath,
    ) -> Pin<Box<dyn Future<Output = Result<FileEntry, VolumeError>> + Send + 'a>> {
        Box::pin(async move {
            let looked = self.inner.fresh_metadata(path).await;
            self.meddle(Moment::Looked, path);
            looked
        })
    }
});

/// [`transfer`] between volumes, where `act` happens at `moment`, once the first answer is given.
async fn transfer_meddled(
    way: Way,
    answers: &[(ConflictResolution, bool)],
    while_asked: impl Fn(&Place, usize) + Send + Sync + 'static,
    moment: Moment,
    act: impl FnOnce(&Place) + Send + 'static,
) -> Ran {
    let place = Place::new(way).await;
    place.save("src/a.txt", INCOMING, 2_000_000);
    place.save("dst/a.txt", SHOWN, 1_000_000);
    run_meddled(way, place, "a.txt", answers, while_asked, moment, act).await
}

async fn run_meddled(
    way: Way,
    place: Place,
    name: &str,
    answers: &[(ConflictResolution, bool)],
    while_asked: impl Fn(&Place, usize) + Send + Sync + 'static,
    moment: Moment,
    act: impl FnOnce(&Place) + Send + 'static,
) -> Ran {
    let armed = Arc::new(AtomicBool::new(false));
    let meddled = place.clone();
    let meddler = Meddler {
        inner: Arc::clone(place.volume_of("dst")),
        moment,
        paths: ["/dst/a.txt", "/dst/box/a.txt"],
        act: Mutex::new(Some(Box::new(move || act(&meddled)))),
        armed: Arc::clone(&armed),
    };
    let through = Through {
        volume: Arc::new(meddler),
        cancel_once: None,
    };
    let while_asked = move |place: &Place, asked| {
        while_asked(place, asked);
        armed.store(true, Ordering::SeqCst);
    };
    run_through(way, place, &[name], answers, while_asked, Some(through)).await
}

/// Saves [`SAVED`] under the first question and [`SAVED_LATER`] under the second.
fn saves_twice(place: &Place, asked: usize) {
    match asked {
        0 => place.save("dst/a.txt", SAVED, 3_000_000),
        1 => place.save("dst/a.txt", SAVED_LATER, 4_000_000),
        _ => {}
    }
}

fn saves_once(place: &Place, asked: usize) {
    if asked == 0 {
        place.save("dst/a.txt", SAVED, 3_000_000);
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_overwrite_holds_for_the_file_it_was_about_and_asks_again_for_another() {
    for way in WAYS {
        let ran = transfer(way, &[(Overwrite, false), (Skip, false)], saves_once).await;
        assert_eq!(ran.place.read("dst/a.txt").await.as_deref(), Some(SAVED), "{way:?}");
        assert_eq!(ran.says_it_changed(), [false, true], "{way:?}");
        let size = |at: usize| {
            ran.prompts[at]
                .destination_size
                .and_then(crate::types::KnownSize::exact)
        };
        assert_eq!(size(0), Some(SHOWN.len() as u64), "{way:?}");
        assert_eq!(size(1), Some(SAVED.len() as u64), "{way:?}: the new facts");
        assert_eq!(ran.prompts[1].destination_modified, Some(3_000_000), "{way:?}");
        // The skipped file keeps its original, and the rest of the transfer went on.
        assert_eq!(ran.place.read("src/a.txt").await.as_deref(), Some(INCOMING), "{way:?}");
        assert_eq!(ran.place.read("dst/z.txt").await.as_deref(), Some(INCOMING), "{way:?}");
        assert!(ran.succeeded, "{way:?}");
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_overwrite_of_the_file_that_was_shown_asks_once() {
    for way in WAYS {
        let ran = transfer(way, &[(Overwrite, false)], |_, _| {}).await;
        assert_eq!(ran.place.read("dst/a.txt").await.as_deref(), Some(INCOMING), "{way:?}");
        assert_eq!(ran.says_it_changed(), [false], "{way:?}");
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_overwrite_of_the_repeated_question_replaces_the_new_file() {
    for way in WAYS {
        let ran = transfer(way, &[(Overwrite, false), (Overwrite, false)], saves_once).await;
        assert_eq!(ran.place.read("dst/a.txt").await.as_deref(), Some(INCOMING), "{way:?}");
        assert_eq!(ran.prompts.len(), 2, "{way:?}");
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_second_change_asks_a_third_time() {
    for way in WAYS {
        let answers = [(Overwrite, false), (Overwrite, false), (Skip, false)];
        let ran = transfer(way, &answers, saves_twice).await;
        assert_eq!(
            ran.place.read("dst/a.txt").await.as_deref(),
            Some(SAVED_LATER),
            "{way:?}"
        );
        assert_eq!(ran.says_it_changed(), [false, true, true], "{way:?}");
    }
}

/// A log or a download that's written to all the time asks again after each Overwrite, and every other
/// answer gets the person out.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_file_that_never_stops_changing_leaves_every_way_out() {
    let ways_out = [
        Some((Skip, false)),
        Some((Rename, false)),
        Some((Overwrite, true)),
        // The script ends, so the last question is canceled.
        None,
    ];
    for way in WAYS {
        for out in ways_out {
            let mut answers = vec![(Overwrite, false); 5];
            answers.extend(out);
            let grows = |place: &Place, asked| {
                place.save("dst/a.txt", &SAVED[..=asked], 3_000_000 + asked as u64);
            };
            let ran = transfer(way, &answers, grows).await;
            assert_eq!(ran.prompts.len(), 6, "{way:?} {out:?}");
            assert_eq!(ran.succeeded, out.is_some(), "{way:?} {out:?}");
            let there = ran.place.read("dst/a.txt").await;
            let replaced = there.as_deref() == Some(INCOMING);
            assert_eq!(replaced, out == Some((Overwrite, true)), "{way:?} {out:?}");
        }
    }
}

/// "Overwrite all" was never about the one file on screen.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn overwrite_all_takes_whatever_is_there() {
    for way in WAYS {
        let ran = transfer(way, &[(Overwrite, true)], saves_once).await;
        assert_eq!(ran.place.read("dst/a.txt").await.as_deref(), Some(INCOMING), "{way:?}");
        assert_eq!(ran.prompts.len(), 1, "{way:?}");
    }
}

/// The two that compare hold for what's there too: the saved file is bigger and newer, so it stays.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn overwrite_all_older_and_smaller_compare_the_file_that_is_there_now() {
    for way in WAYS {
        for answer in [OverwriteOlder, OverwriteSmaller] {
            let ran = transfer(way, &[(answer, true)], saves_once).await;
            let there = ran.place.read("dst/a.txt").await;
            assert_eq!(there.as_deref(), Some(SAVED), "{way:?} {answer:?}");
            assert_eq!(ran.prompts.len(), 1, "{way:?} {answer:?}");

            let ran = transfer(way, &[(answer, true)], |_, _| {}).await;
            let there = ran.place.read("dst/a.txt").await;
            assert_eq!(there.as_deref(), Some(INCOMING), "{way:?} {answer:?}: unchanged");
        }
    }
}

/// An agent can give a comparing answer for one file: that one is about the file it saw.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_comparing_answer_for_one_file_asks_again_too() {
    for way in WAYS {
        for answer in [OverwriteOlder, OverwriteSmaller] {
            let ran = transfer(way, &[(answer, false), (Skip, false)], saves_once).await;
            let there = ran.place.read("dst/a.txt").await;
            assert_eq!(there.as_deref(), Some(SAVED), "{way:?} {answer:?}");
            assert_eq!(ran.says_it_changed(), [false, true], "{way:?} {answer:?}");
        }
    }
}

/// Neither replaces anything, so neither is asked twice.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn skip_and_keep_both_hold_whatever_is_there() {
    for way in WAYS {
        for all in [false, true] {
            let ran = transfer(way, &[(Skip, all)], saves_once).await;
            assert_eq!(ran.place.read("dst/a.txt").await.as_deref(), Some(SAVED), "{way:?}");
            assert_eq!(ran.prompts.len(), 1, "{way:?}");

            let ran = transfer(way, &[(Rename, all)], saves_once).await;
            assert_eq!(ran.place.read("dst/a.txt").await.as_deref(), Some(SAVED), "{way:?}");
            let beside = ran.place.read("dst/a (1).txt").await;
            assert_eq!(beside.as_deref(), Some(INCOMING), "{way:?}");
            assert_eq!(ran.prompts.len(), 1, "{way:?}");
        }
    }
}

/// An "Overwrite all" about two files is no yes to replacing a folder.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_folder_that_took_the_name_meanwhile_is_asked_about() {
    for way in WAYS {
        for all in [false, true] {
            let ran = transfer(way, &[(Overwrite, all), (Skip, false)], |place, asked| {
                if asked == 0 {
                    place.save_a_folder("dst/a.txt");
                }
            })
            .await;
            let inside = ran.place.read("dst/a.txt/inside.txt").await;
            assert_eq!(inside.as_deref(), Some(SAVED), "{way:?} all={all}");
            assert_eq!(ran.says_it_changed(), [false, true], "{way:?} all={all}");
            assert!(ran.prompts[1].destination_is_directory, "{way:?} all={all}");
        }
    }
}

/// An incoming folder asked about over a file finds a folder there by the time the answer is in: what's
/// in that one stays, whatever the answer was.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_folder_never_replaces_one_that_took_the_files_name_meanwhile() {
    for way in WAYS {
        for all in [false, true] {
            let place = Place::new(way).await;
            place.make_a_folder("src/album");
            place.save("src/album/song.txt", INCOMING, 2_000_000);
            place.save("src/z.txt", INCOMING, 2_000_000);
            place.save("dst/album", SHOWN, 1_000_000);
            let names = ["album", "z.txt"];
            let ran = run(way, place, &names, &[(Overwrite, all)], |place, asked| {
                if asked == 0 {
                    place.save_a_folder("dst/album");
                }
            })
            .await;
            let inside = ran.place.read("dst/album/inside.txt").await;
            assert_eq!(inside.as_deref(), Some(SAVED), "{way:?} all={all}");
            let moved = ran.place.read("dst/album/song.txt").await;
            let kept = ran.place.read("src/album/song.txt").await;
            assert!(
                moved.is_some() || kept.is_some(),
                "{way:?} all={all}: the song is somewhere"
            );
            assert_eq!(ran.prompts.len(), 1, "{way:?} all={all}: folders are never asked about");
            let rest = ran.place.read("dst/z.txt").await;
            assert_eq!(rest.as_deref(), Some(INCOMING), "{way:?} all={all}: the rest went on");
            assert!(ran.succeeded, "{way:?} all={all}");
        }
    }
}

/// Canceling the repeated question ends the transfer, and the new file stays.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_cancel_of_the_repeated_question_works() {
    for way in WAYS {
        // The script ends after the first answer, and the next prompt cancels.
        let ran = transfer(way, &[(Overwrite, false)], saves_once).await;
        assert_eq!(ran.place.read("dst/a.txt").await.as_deref(), Some(SAVED), "{way:?}");
        assert_eq!(ran.place.read("src/a.txt").await.as_deref(), Some(INCOMING), "{way:?}");
        assert_eq!(ran.prompts.len(), 2, "{way:?}");
    }
}

/// A later file that grew while the question about the first was open is compared as it is when its
/// own turn comes.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_all_answer_reads_the_next_file_when_its_turn_comes() {
    for way in WAYS {
        for answer in [OverwriteOlder, OverwriteSmaller] {
            let place = Place::new(way).await;
            for name in ["a.txt", "b.txt", "c.txt"] {
                place.save(&format!("src/{name}"), INCOMING, 2_000_000);
                place.save(&format!("dst/{name}"), SHOWN, 1_000_000);
            }
            // Several can clash at once between volumes, so which one is asked about first is open.
            let ran = run(
                way,
                place,
                &["a.txt", "b.txt", "c.txt"],
                &[(answer, true)],
                |place, _| {
                    for name in ["a.txt", "b.txt", "c.txt"] {
                        place.save(&format!("dst/{name}"), SAVED, 3_000_000);
                    }
                },
            )
            .await;
            for name in ["a.txt", "b.txt", "c.txt"] {
                let there = ran.place.read(&format!("dst/{name}")).await;
                assert_eq!(there.as_deref(), Some(SAVED), "{way:?} {answer:?} {name}");
            }
        }
    }
}

/// A file that went while the question was open leaves nothing to replace, so the answer goes ahead,
/// whichever kind of Overwrite it is.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_item_that_went_meanwhile_leaves_its_name_free() {
    for way in WAYS {
        for answer in [Overwrite, OverwriteOlder, OverwriteSmaller] {
            for all in [false, true] {
                let ran = transfer(way, &[(answer, all)], |place, _| place.remove("dst/a.txt")).await;
                let there = ran.place.read("dst/a.txt").await;
                assert_eq!(there.as_deref(), Some(INCOMING), "{way:?} {answer:?} all={all}");
                assert_eq!(ran.prompts.len(), 1, "{way:?} {answer:?} all={all}");
                assert!(ran.succeeded, "{way:?} {answer:?} all={all}");
            }
        }
    }
}

/// The same for a folder that was to replace a file.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_folder_takes_the_name_of_a_file_that_went_meanwhile() {
    for way in WAYS {
        for all in [false, true] {
            let place = Place::new(way).await;
            place.make_a_folder("src/album");
            place.save("src/album/song.txt", INCOMING, 2_000_000);
            place.save("dst/album", SHOWN, 1_000_000);
            let answers = [(Overwrite, all)];
            let ran = run(way, place, &["album"], &answers, |place, _| place.remove("dst/album")).await;
            let landed = ran.place.read("dst/album/song.txt").await;
            assert_eq!(landed.as_deref(), Some(INCOMING), "{way:?} all={all}");
            assert!(ran.succeeded, "{way:?} all={all}");
        }
    }
}

/// With the folder it was headed for gone as well, nothing lands, so a move keeps its original.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_destination_folder_that_went_meanwhile_loses_nothing() {
    for way in WAYS {
        let ran = transfer(way, &[(Overwrite, false)], |place, _| {
            place.remove("dst/a.txt");
            place.remove("dst");
        })
        .await;
        for name in ["a.txt", "z.txt"] {
            let original = ran.place.read(&format!("src/{name}")).await;
            let landed = ran.place.read(&format!("dst/{name}")).await;
            let kept = original.or(landed);
            assert_eq!(kept.as_deref(), Some(INCOMING), "{way:?} {name}");
        }
    }
}

/// A folder that takes the name between the looks after the answer was never on screen either.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_folder_that_took_the_name_as_the_answer_is_acted_on_is_asked_about() {
    for way in VOLUME_WAYS {
        let ran = transfer_meddled(
            way,
            &[(Overwrite, false), (Skip, false)],
            |_, _| {},
            Moment::TypeAsked,
            |place| place.save_a_folder("dst/a.txt"),
        )
        .await;
        let inside = ran.place.read("dst/a.txt/inside.txt").await;
        assert_eq!(inside.as_deref(), Some(SAVED), "{way:?}");
        assert_eq!(ran.says_it_changed(), [false, true], "{way:?}");
        assert_eq!(ran.place.read("src/a.txt").await.as_deref(), Some(INCOMING), "{way:?}");
    }
}

/// The name was free when the look found nothing, so a file that comes back to it isn't replaced.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_file_that_comes_back_to_a_name_found_free_stays() {
    for way in VOLUME_WAYS {
        let ran = transfer_meddled(
            way,
            &[(Overwrite, false)],
            |place, _| place.remove("dst/a.txt"),
            Moment::Looked,
            |place| place.save("dst/a.txt", SAVED, 3_000_000),
        )
        .await;
        assert_eq!(ran.place.read("dst/a.txt").await.as_deref(), Some(SAVED), "{way:?}");
        assert_eq!(ran.place.read("src/a.txt").await.as_deref(), Some(INCOMING), "{way:?}");
        assert!(!ran.succeeded, "{way:?}: it says that the item didn't land");
    }
}

/// The share drops as the answer is given and stays away: Cancel ends the wait, and nothing changed.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_cancel_ends_a_look_that_waits_for_a_lost_share() {
    for way in VOLUME_WAYS {
        let place = Place::new(way).await;
        place.save("src/a.txt", INCOMING, 2_000_000);
        place.save("dst/a.txt", SHOWN, 1_000_000);
        let share = OutageVolume::wrap(Arc::clone(place.volume_of("dst")), &format!("look-{way:?}"));
        let waited_for = Arc::clone(&share);
        let through = Through {
            volume: Arc::clone(&share) as Arc<dyn Volume>,
            cancel_once: Some(Arc::new(move || waited_for.reconnect_attempts() > 0)),
        };
        let went = move |_: &Place, _| share.go_away();
        let ran = run_through(way, place, &["a.txt"], &[(Overwrite, false)], went, Some(through)).await;
        assert_eq!(ran.place.read("dst/a.txt").await.as_deref(), Some(SHOWN), "{way:?}");
        assert_eq!(ran.place.read("src/a.txt").await.as_deref(), Some(INCOMING), "{way:?}");
        assert!(!ran.succeeded, "{way:?}");
        assert_eq!(ran.prompts.len(), 1, "{way:?}");
    }
}

/// A clash inside a folder that merges goes through walks of its own, with the same answers.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_clash_inside_a_merged_folder_holds_to_its_item_too() {
    let boxes = async |way| {
        let place = Place::new(way).await;
        place.make_a_folder("src/box");
        place.make_a_folder("dst/box");
        place.save("src/box/a.txt", INCOMING, 2_000_000);
        place.save("dst/box/a.txt", SHOWN, 1_000_000);
        place
    };
    for way in WAYS {
        let answers = [(Overwrite, false), (Skip, false)];
        let saved = |place: &Place, asked| {
            if asked == 0 {
                place.save("dst/box/a.txt", SAVED, 3_000_000);
            }
        };
        let ran = run(way, boxes(way).await, &["box"], &answers, saved).await;
        assert_eq!(ran.place.read("dst/box/a.txt").await.as_deref(), Some(SAVED), "{way:?}");
        assert_eq!(
            ran.place.read("src/box/a.txt").await.as_deref(),
            Some(INCOMING),
            "{way:?}"
        );
        assert_eq!(ran.says_it_changed(), [false, true], "{way:?}");

        let went = |place: &Place, _| place.remove("dst/box/a.txt");
        let ran = run(way, boxes(way).await, &["box"], &[(Overwrite, false)], went).await;
        assert_eq!(
            ran.place.read("dst/box/a.txt").await.as_deref(),
            Some(INCOMING),
            "{way:?}"
        );
        assert!(ran.succeeded, "{way:?}");
    }
}

/// A folder inside a merged one takes a name found free, and leaves a file that came back to it.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_merged_folders_child_leaves_what_comes_back_to_a_name_found_free() {
    for way in VOLUME_WAYS {
        let place = Place::new(way).await;
        for folder in ["src/box", "src/box/a.txt", "dst/box"] {
            place.make_a_folder(folder);
        }
        place.save("src/box/a.txt/song.txt", INCOMING, 2_000_000);
        place.save("dst/box/a.txt", SHOWN, 1_000_000);
        let ran = run_meddled(
            way,
            place,
            "box",
            &[(Overwrite, false)],
            |place, _| place.remove("dst/box/a.txt"),
            Moment::Looked,
            |place| place.save("dst/box/a.txt", SAVED, 3_000_000),
        )
        .await;
        assert_eq!(ran.place.read("dst/box/a.txt").await.as_deref(), Some(SAVED), "{way:?}");
        let song = ran.place.read("src/box/a.txt/song.txt").await;
        assert_eq!(song.as_deref(), Some(INCOMING), "{way:?}");
    }
}

/// A disk volume with a root of its own takes paths from that root, and the look finds the item there.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_answer_on_a_volume_of_one_folder_is_held_to_the_item_in_that_folder() {
    let place = Place::new(Way::VolumeCopy).await;
    place.save("src/a.txt", INCOMING, 2_000_000);
    let disk = Arc::new(TestDir::new("conflict_look_folder_volume"));
    std::fs::create_dir(disk.join("dst")).unwrap();
    std::fs::write(disk.join("dst/a.txt"), SHOWN).unwrap();
    let volume =
        cmdr_local::LocalVolume::local_folder("Folder", disk.join(""), crate::host::testing::pane_order_host());
    let through = Through {
        volume: Arc::new(volume),
        cancel_once: None,
    };
    let there = Arc::clone(&disk);
    let saved = move |_: &Place, asked| {
        if asked == 0 {
            std::fs::write(there.join("dst/a.txt"), SAVED).unwrap();
        }
    };
    let answers = [(Overwrite, false), (Skip, false)];
    let ran = run_through(Way::VolumeCopy, place, &["a.txt"], &answers, saved, Some(through)).await;
    assert_eq!(std::fs::read(disk.join("dst/a.txt")).unwrap(), SAVED);
    assert_eq!(ran.says_it_changed(), [false, true]);
}
