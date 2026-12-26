//! A move off a share that the OS mounted, whose files show their real date only once they're opened
//! (`crate::mounted_dates`, #2538): an untouched one goes, and a save is kept whenever it's made.

use std::future::Future;
use std::path::{Path, PathBuf};
use std::pin::Pin;
use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use super::*;
use crate::event_sinks::CollectorEventSink;
use crate::mounted_dates::played::PlayedMount;
use crate::testing::{TestOperations, app_path_buf, app_path_of};
use crate::types::AppearedDuringMove;
use cmdr_fs::entry::FileEntry;
use cmdr_fs::metadata::MetadataAsk;
use cmdr_fs::testing::TestDir;
use cmdr_fs::volume::{BatchScanResult, InMemoryVolume, ScanBoundary, StreamLength, VolumeReadStream};

/// When someone saves over the original. Every gap a move has.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Moment {
    /// The move has counted the file, and hasn't opened it.
    BeforeTheLook,
    /// Its folder is listed for the copy, and it isn't opened yet.
    OnceListed,
    /// It has its date, and no byte is read yet.
    BeforeTheRead,
    /// Some of it is read.
    DuringTheRead,
    /// All of it is read, and it hasn't landed.
    AfterTheRead,
    /// It landed, and the sweep is about to look again.
    BeforeTheLastLook,
}

const OLD: &[u8] = b"old!";
const NEW: &[u8] = b"new!";

/// The date the Mac shows, and the server's own: in the next second, though close by.
fn shown() -> SystemTime {
    UNIX_EPOCH + Duration::from_millis(1_700_000_000_990)
}

fn kept() -> SystemTime {
    shown() + Duration::from_millis(40)
}

/// One file on a played mount, saved over once at a [`Moment`].
struct Source {
    inner: Arc<dyn Volume>,
    mount: PlayedMount,
    file: PathBuf,
    /// The save's own date.
    saved: SystemTime,
    due: Mutex<Option<Moment>>,
}

impl Source {
    fn reached(&self, moment: Moment) {
        if self.due.lock_ignore_poison().take_if(|due| *due == moment).is_some() {
            // Of the same length, and nothing shows it until the next open.
            let shows = std::fs::metadata(&self.file)
                .and_then(|file| file.modified())
                .expect("a date");
            self.mount.save(&self.file, NEW, shows, self.saved);
        }
    }
}

struct SharedSource(Arc<Source>);

impl std::ops::Deref for SharedSource {
    type Target = Source;
    fn deref(&self) -> &Source {
        &self.0
    }
}

/// Hands the file out in one piece, and says when.
struct Reading {
    inner: Box<dyn VolumeReadStream>,
    source: Arc<Source>,
}

impl VolumeReadStream for Reading {
    fn next_chunk(&mut self) -> Pin<Box<dyn Future<Output = Option<Result<Vec<u8>, VolumeError>>> + Send + '_>> {
        Box::pin(async move {
            let chunk = self.inner.next_chunk().await;
            self.source.reached(match chunk {
                Some(_) => Moment::DuringTheRead,
                None => Moment::AfterTheRead,
            });
            chunk
        })
    }
    fn total_size(&self) -> StreamLength {
        self.inner.total_size()
    }
    fn bytes_read(&self) -> u64 {
        self.inner.bytes_read()
    }
    fn modified_at(&self) -> Option<SystemTime> {
        self.inner.modified_at()
    }
}

crate::forward_volume_methods!(impl Volume for SharedSource, inner => every_other_method {
    fn as_any(&self) -> &dyn std::any::Any {
        self
    }
    fn scan_for_copy_batch_with_boundary<'a>(
        &'a self,
        paths: &'a [AppPathBuf],
        boundary: &'a ScanBoundary<'a>,
    ) -> Pin<Box<dyn Future<Output = Result<BatchScanResult, VolumeError>> + Send + 'a>> {
        Box::pin(async move {
            let scanned = self.inner.scan_for_copy_batch_with_boundary(paths, boundary).await;
            self.reached(Moment::BeforeTheLook);
            scanned
        })
    }
    fn list_directory_as_source<'a>(
        &'a self,
        path: &'a AppPath,
    ) -> Pin<Box<dyn Future<Output = Result<Vec<FileEntry>, VolumeError>> + Send + 'a>> {
        Box::pin(async move {
            let rows = self.inner.list_directory_as_source(path).await;
            self.reached(Moment::OnceListed);
            rows
        })
    }
    fn open_read_stream_for_copy<'a>(
        &'a self,
        path: &'a AppPath,
        size_hint: Option<u64>,
        ask: MetadataAsk,
    ) -> Pin<Box<dyn Future<Output = Result<Box<dyn VolumeReadStream>, VolumeError>> + Send + 'a>> {
        Box::pin(async move {
            self.reached(Moment::BeforeTheRead);
            self.mount.opened(&self.file);
            let inner = self.inner.open_read_stream_for_copy(path, size_hint, ask).await?;
            Ok(Box::new(Reading { inner, source: Arc::clone(&self.0) }) as Box<dyn VolumeReadStream>)
        })
    }
});

/// Where the bytes of one move ended up.
struct Moved {
    at_the_source: Option<Vec<u8>>,
    at_the_destination: Vec<u8>,
    stayed: Option<AppearedDuringMove>,
}

/// Moves `docs/a.txt`, picked by itself or in its folder, while someone saves over it at `due`, which dates it `saved`.
async fn move_while(picked_alone: bool, due: Option<Moment>, saved: SystemTime) -> Moved {
    let dir = TestDir::new("move_mounted_dates");
    let folder = dir.join("docs");
    std::fs::create_dir(&folder).expect("mkdir");
    let file = folder.join("a.txt");
    let mount = PlayedMount::at(&folder);
    // Where someone saves, only that may change a date, or the test proves nothing.
    mount.save(&file, OLD, shown(), if due.is_some() { shown() } else { kept() });
    let local = cmdr_local::LocalVolume::local_folder("Share", &*dir, crate::host::testing::pane_order_host());
    let source = Arc::new(Source {
        inner: Arc::new(local),
        mount,
        file: file.clone(),
        saved,
        due: Mutex::new(due),
    });
    let engine = TestOperations::new();
    let mut state = engine.new_operation_state(Duration::ZERO);
    // One batch, so the sweep comes after the copy.
    state.barriers = cmdr_fs::durable::DeviceBarriers::with_interval(Duration::MAX);
    let on_sweep = Arc::clone(&source);
    let dest = Arc::new(LandsThenTells {
        inner: Arc::new(InMemoryVolume::new("Dest").with_space_info(10_000_000, 10_000_000)),
        landed: Box::new(move || on_sweep.reached(Moment::BeforeTheLastLook)),
    });
    let events = Arc::new(CollectorEventSink::new());
    let picked: &Path = if picked_alone { &file } else { &folder };
    move_volumes_with_progress(
        events.clone(),
        &OperationId::from_wire("op-mounted-dates"),
        &Arc::new(state),
        Arc::new(SharedSource(Arc::clone(&source))),
        &[app_path_of(picked)],
        Arc::clone(&dest) as Arc<dyn Volume>,
        &app_path_buf("/"),
        &VolumeCopyConfig::default(),
    )
    .await
    .expect("the move completes");
    assert!(
        source.due.lock_ignore_poison().is_none(),
        "precondition: someone saved at {due:?}"
    );
    let landed = app_path_buf(if picked_alone { "/a.txt" } else { "/docs/a.txt" });
    let mut stream = dest.inner.open_read_stream(&landed).await.expect("it landed");
    let mut at_the_destination = Vec::new();
    while let Some(chunk) = stream.next_chunk().await {
        at_the_destination.extend(chunk.expect("read"));
    }
    let complete = events.complete.lock_ignore_poison();
    Moved {
        at_the_source: std::fs::read(&file).ok(),
        at_the_destination,
        stayed: complete[0].appeared_during_move.clone(),
    }
}

/// A destination that says when a copy got its name, after which its original goes.
struct LandsThenTells {
    inner: Arc<InMemoryVolume>,
    landed: Box<dyn Fn() + Send + Sync>,
}

crate::forward_volume_methods!(impl Volume for LandsThenTells, inner => every_other_method {
    fn as_any(&self) -> &dyn std::any::Any {
        self
    }
    fn rename<'a>(
        &'a self,
        from: &'a AppPath,
        to: &'a AppPath,
        force: bool,
    ) -> Pin<Box<dyn Future<Output = Result<(), VolumeError>> + Send + 'a>> {
        Box::pin(async move {
            let landed = self.inner.rename(from, to, force).await;
            (self.landed)();
            landed
        })
    }
});

/// ❗ #2538: the copy's own open brings the real date, which used to read as a save.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_file_nobody_touched_goes_though_opening_it_changes_its_date() {
    for picked_alone in [true, false] {
        let moved = move_while(picked_alone, None, kept()).await;
        assert!(moved.stayed.is_none(), "alone: {picked_alone}: {:?}", moved.stayed);
        assert_eq!(moved.at_the_source, None, "alone: {picked_alone}");
        assert_eq!(moved.at_the_destination, OLD, "alone: {picked_alone}");
    }
}

/// ❗ Wherever a save falls, its bytes are somewhere afterward. One made before the read is what
/// moved; any later one is only in the original, which stays, though no date shows it before an open.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_save_in_any_gap_of_the_move_is_kept() {
    // The second one is in the same second as the old date, which a volume's row can't tell apart.
    for saved in [kept() + Duration::from_secs(5), shown() + Duration::from_millis(5)] {
        saves_in_every_gap(saved).await;
    }
}

async fn saves_in_every_gap(saved: SystemTime) {
    for picked_alone in [true, false] {
        for (moment, original_stays) in [
            (Moment::BeforeTheLook, false),
            (Moment::OnceListed, false),
            (Moment::BeforeTheRead, true),
            (Moment::DuringTheRead, true),
            (Moment::AfterTheRead, true),
            (Moment::BeforeTheLastLook, true),
        ] {
            if picked_alone && moment == Moment::OnceListed {
                continue;
            }
            let what = format!("{moment:?}, alone: {picked_alone}, saved: {saved:?}");
            let moved = move_while(picked_alone, Some(moment), saved).await;
            if original_stays {
                assert_eq!(moved.at_the_source.as_deref(), Some(NEW), "{what}");
                assert_eq!(moved.stayed.map(|left| left.changed_count), Some(1), "{what}");
            } else {
                assert_eq!(moved.at_the_source, None, "{what}");
                assert_eq!(moved.at_the_destination, NEW, "{what}");
            }
        }
    }
}

/// Two files in a folder on a played mount, about to move to a server.
struct TwoFiles {
    dir: TestDir,
    mount: PlayedMount,
    dest: Arc<InMemoryVolume>,
}

impl TwoFiles {
    fn new() -> Self {
        let dir = TestDir::new("move_mounted_dates_two");
        let folder = dir.join("docs");
        std::fs::create_dir(&folder).expect("mkdir");
        let mount = PlayedMount::at(&folder);
        for name in ["a.txt", "b.txt"] {
            std::fs::write(folder.join(name), OLD).expect("seed");
        }
        Self {
            dir,
            mount,
            dest: Arc::new(InMemoryVolume::new("Dest").with_space_info(10_000_000, 10_000_000)),
        }
    }

    fn file(&self, name: &str) -> PathBuf {
        self.dir.join("docs").join(name)
    }

    async fn move_away(
        &self,
        state: &Arc<WriteOperationState>,
        landed: impl Fn() + Send + Sync + 'static,
    ) -> Result<(), WriteFailure> {
        let source =
            cmdr_local::LocalVolume::local_folder("Share", &*self.dir, crate::host::testing::pane_order_host());
        let dest = LandsThenTells {
            inner: Arc::clone(&self.dest),
            landed: Box::new(landed),
        };
        move_volumes_with_progress(
            Arc::new(CollectorEventSink::new()),
            &OperationId::from_wire("op-mounted-dates-two"),
            state,
            Arc::new(source),
            &[app_path_of(&self.dir.join("docs"))],
            Arc::new(dest),
            &app_path_buf("/"),
            &VolumeCopyConfig::default(),
        )
        .await
    }
}

/// ❗ The walk opens the next file while the ones before it copy. Those move only while the walk
/// polls them, so an open awaited by itself would stop them all for as long as the share takes.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_slow_open_holds_up_no_other_file() {
    let files = TwoFiles::new();
    let (landed, first_landed) = std::sync::mpsc::channel();
    let landed_meanwhile = Arc::new(Mutex::new(None));
    let answer = Arc::clone(&landed_meanwhile);
    files.mount.hold_the_open_of(&files.file("b.txt"), move || {
        let came = first_landed.recv_timeout(Duration::from_secs(5)).is_ok();
        *answer.lock_ignore_poison() = Some(came);
    });
    let engine = TestOperations::new();
    let state = Arc::new(engine.new_operation_state(Duration::ZERO));

    let on_landing = move || {
        // Nobody listens once the open is over.
        let _ = landed.send(());
    };
    files.move_away(&state, on_landing).await.expect("the move completes");

    assert_eq!(
        *landed_meanwhile.lock_ignore_poison(),
        Some(true),
        "a.txt lands while b.txt opens"
    );
}

/// A server that went silent answers an open late or never. A Cancel doesn't wait for it, and the
/// original it was about stays.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_cancel_ends_a_move_whose_file_wont_open() {
    for at_the_last_look in [false, true] {
        let files = Arc::new(TwoFiles::new());
        let engine = TestOperations::new();
        let mut state = engine.new_operation_state(Duration::ZERO);
        state.barriers = cmdr_fs::durable::DeviceBarriers::with_interval(Duration::MAX);
        let state = Arc::new(state);
        let (release, held) = std::sync::mpsc::channel::<()>();
        let hold = {
            let (files, state) = (Arc::clone(&files), Arc::clone(&state));
            let held = Mutex::new(Some(held));
            move || {
                let Some(held) = held.lock_ignore_poison().take() else {
                    return;
                };
                let state = Arc::clone(&state);
                files.mount.hold_the_open_of(&files.file("b.txt"), move || {
                    state.intent().set_for_test(crate::OperationIntent::Stopped);
                    state.stop_work.cancel();
                    // Until the test lets go, long after the move has to be over.
                    let _ = held.recv_timeout(Duration::from_secs(20));
                });
            }
        };
        if !at_the_last_look {
            hold();
        }
        let lands = Mutex::new(0);
        let on_landing = move || {
            let mut lands = lands.lock_ignore_poison();
            *lands += 1;
            if at_the_last_look && *lands == 2 {
                hold();
            }
        };

        let ended = tokio::time::timeout(Duration::from_secs(10), files.move_away(&state, on_landing)).await;

        // The open may be over by now.
        let _ = release.send(());
        let ended = ended.expect("the Cancel doesn't wait for the open");
        assert!(
            matches!(
                ended.map_err(|failure| failure.error),
                Err(WriteOperationError::Cancelled { .. })
            ),
            "at the last look: {at_the_last_look}"
        );
        assert_eq!(std::fs::read(files.file("b.txt")).expect("it stays"), OLD);
    }
}
