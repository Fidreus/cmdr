//! The states inside one call, which the copies between calls can't show.

use std::ops::ControlFlow;
use std::sync::Arc;

use cmdr_fs::app_path;
use cmdr_fs::app_path::AppPath;
use cmdr_fs::volume::{InMemoryVolume, StreamLength, Volume, VolumeError, WriteMode};

use super::capture::{CrashState, CrashWatch, Keep, Moment, WatchedSide};
use super::freeze_tests::{HeldRead, listing};
use crate::fuzzing::personality::{Backend, Personality};
use crate::fuzzing::scripted_volume::{CallTrace, CallWatch, ScriptedVolume, Side};
use crate::fuzzing::world::SIDE_A_ID;
use crate::in_flight_temps::LogTape;

const ORIGINAL: &[u8] = b"the original";

/// A `backend` holding `/one.bin` and `/two.bin`, watched.
async fn watched(backend: Backend) -> (Arc<CrashWatch>, Arc<ScriptedVolume>) {
    let personality = Personality::normalize(backend as u16);
    let store = Arc::new(personality.store(SIDE_A_ID));
    for path in [app_path!("/one.bin"), app_path!("/two.bin")] {
        store.create_file(path, ORIGINAL).await.expect("file");
    }
    let sides = vec![WatchedSide {
        side: Side::A,
        store: Arc::clone(&store),
        row: backend.row(),
    }];
    let watch = CrashWatch::new(sides, LogTape::default(), Box::new(Vec::new), Keep::Every).on_this_thread();
    let watch = Arc::new(watch);
    let trace = Arc::new(CallTrace::default());
    trace.watch_with(Arc::clone(&watch) as Arc<dyn CallWatch>);
    let volume = ScriptedVolume::wrap(store as Arc<dyn Volume>, Side::A, trace);
    watch.step_starts(0);
    (watch, volume)
}

async fn write(volume: &ScriptedVolume, path: &AppPath, mode: WriteMode) -> Result<u64, VolumeError> {
    let stream = Box::new(HeldRead::of(vec![b"one".to_vec(), b"two".to_vec()]));
    let on = |_| ControlFlow::Continue(());
    let written = volume.write_from_stream(path, mode, StreamLength::Known(6), stream, &on);
    written.await.map(|_| 6)
}

/// What `/one.bin` holds in each state taken partway through a call, the rest being as it was.
fn cut_off(states: &[CrashState]) -> Vec<Vec<u8>> {
    let partway = states.iter().filter(|state| state.point.moment == Moment::Partway);
    partway
        .map(|state| {
            let [(_, image)] = state.stores.as_slice() else {
                panic!("one side");
            };
            let held = listing(&InMemoryVolume::new(SIDE_A_ID).holding(image));
            assert_eq!(held["/two.bin"].as_deref(), Some(ORIGINAL));
            held["/one.bin"].clone().expect("a file")
        })
        .collect()
}

/// ❗ A write over a file that's there leaves neither version whole when it's cut off.
#[tokio::test]
async fn a_write_cut_off_over_a_file_leaves_part_of_the_new_one() {
    let (watch, volume) = watched(Backend::Smb).await;
    write(&volume, app_path!("/one.bin"), WriteMode::CreateOrReplace)
        .await
        .expect("it replaces");
    let [held] = &cut_off(&watch.step_ends().states)[..] else {
        panic!("one state partway through the write");
    };
    assert!(held != ORIGINAL && held != b"onetwo", "{held:?}");
}

#[tokio::test]
async fn a_write_the_volume_refused_or_publishes_whole_is_never_cut_off() {
    let (watch, volume) = watched(Backend::Smb).await;
    let refused = write(&volume, app_path!("/one.bin"), WriteMode::CreateNew).await;
    assert!(matches!(refused, Err(VolumeError::AlreadyExists(_))), "{refused:?}");
    assert_eq!(cut_off(&watch.step_ends().states), Vec::<Vec<u8>>::new());

    let (watch, volume) = watched(Backend::S3).await;
    write(&volume, app_path!("/one.bin"), WriteMode::CreateOrReplace)
        .await
        .expect("it replaces");
    assert_eq!(cut_off(&watch.step_ends().states), Vec::<Vec<u8>>::new());
}

/// A call off the runtime takes no state once it returns, so ❌ none may change anything: the watch
/// would miss what it did.
#[tokio::test]
#[should_panic(expected = "off the runtime")]
async fn a_change_off_the_runtime_is_turned_down() {
    let (watch, volume) = watched(Backend::Smb).await;
    std::thread::spawn(move || {
        let made = futures_util::FutureExt::now_or_never(volume.create_directory(app_path!("/album")));
        assert!(matches!(made, Some(Ok(()))));
    })
    .join()
    .expect("the thread ends");
    let _ = watch.step_ends();
}
