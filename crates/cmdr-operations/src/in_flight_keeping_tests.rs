//! An original on its way to a ` (recovered)` name: the launch after a run that ended right there
//! says where it is, and one that never moved goes home without a word.

use std::sync::Arc;
use std::time::Duration;

use cmdr_fs::app_path;
use cmdr_fs::app_path::AppPath;
use cmdr_fs::ignore_poison::IgnorePoison;
use cmdr_fs::testing::{TestDir, test_volume_id};
use cmdr_fs::volume::{InMemoryVolume, Volume};

use super::*;
use crate::testing::TestOperations;
use crate::types::KeptLeftover;

const NAS: &str = "nas";
const ORIGINAL: &[u8] = b"the original";

fn aside() -> &'static AppPath {
    app_path!("/docs/a.txt.cmdr-temp-1")
}

/// What the launch after a run did, which had set `/docs/a.txt` aside and was giving it the name
/// `/docs/a (recovered).txt` when it ended: the share it left and the notices it raised.
async fn launch_after(store: InMemoryVolume, holds: &[(&AppPath, &[u8])]) -> (Arc<InMemoryVolume>, Vec<KeptLeftover>) {
    let dir = TestDir::new("ledger-keeping");
    let store = Arc::new(store);
    store.create_directory(app_path!("/docs")).await.expect("the folder");
    for (path, bytes) in holds {
        store.create_file(path, bytes).await.expect("a file");
    }
    let ledger = Ledger::recording_in(&dir);
    let state = TestOperations::new().new_operation_state(Duration::from_millis(50));
    let state = state.with_in_flight_ledger(ledger.clone());
    let kind = ItemKind::VolumeAside {
        destination: app_path!("/docs/a.txt").to_owned(),
    };
    let home = VolumeHome::new(&test_volume_id(NAS));
    let (mut tracked, on_disk) = track_in(&state, home, kind, aside()).await;
    assert_eq!(on_disk, OnDisk::Written);
    let keeping = Keeping::of(&state, &mut tracked);
    keeping.at(Some("a (recovered).txt".to_owned())).await;
    assert_eq!(
        Ledger::replay_log(&dir),
        [keeping.record()],
        "one record, and it's on disk"
    );
    ledger.die();

    let engine = TestOperations::new();
    engine
        .volumes()
        .register(&test_volume_id(NAS), Arc::clone(&store) as Arc<dyn Volume>);
    let (next, data_dir) = (Ledger::for_test(), dir.to_path_buf());
    let events = Arc::clone(engine.events());
    let recorded = tokio::task::spawn_blocking(move || {
        next.launch_in(&data_dir, &engine).wait();
        next.live_paths()
    });
    assert!(recorded.await.expect("the launch").is_empty());
    let notices = events.leftovers_kept.lock_ignore_poison();
    (store, notices.iter().map(|event| event.kept.clone()).collect())
}

async fn bytes_at(store: &InMemoryVolume, path: &AppPath) -> Vec<u8> {
    let mut stream = store.open_read_stream(path).await.expect("a file");
    let mut bytes = Vec::new();
    while let Some(chunk) = stream.next_chunk().await {
        bytes.extend(chunk.expect("it reads"));
    }
    bytes
}

#[tokio::test(flavor = "multi_thread")]
async fn an_original_that_got_its_recovered_name_is_said_by_the_next_launch() {
    let store = InMemoryVolume::new("nas");
    let holds: [(&AppPath, &[u8]); 2] = [
        (app_path!("/docs/a.txt"), b"somebody else's"),
        (app_path!("/docs/a (recovered).txt"), ORIGINAL),
    ];
    let (store, notices) = launch_after(store, &holds).await;
    let [KeptLeftover::OriginalKept { name, kept_name }] = &notices[..] else {
        panic!("one notice: {notices:?}");
    };
    assert_eq!((name.as_str(), kept_name.as_str()), ("a.txt", "a (recovered).txt"));
    assert_eq!(bytes_at(&store, app_path!("/docs/a (recovered).txt")).await, ORIGINAL);
}

#[tokio::test(flavor = "multi_thread")]
async fn one_the_person_moved_on_since_is_no_news() {
    let (_, notices) = launch_after(InMemoryVolume::new("nas"), &[]).await;
    assert!(notices.is_empty(), "{notices:?}");
}

/// ❗ The name was somebody else's file, so the original never got it, and nobody is told it did.
#[tokio::test(flavor = "multi_thread")]
async fn one_that_never_moved_goes_home_without_a_word() {
    let store = InMemoryVolume::new("nas");
    let holds: [(&AppPath, &[u8]); 2] = [
        (aside(), ORIGINAL),
        (app_path!("/docs/a (recovered).txt"), b"an earlier one"),
    ];
    let (store, notices) = launch_after(store, &holds).await;
    assert!(notices.is_empty(), "{notices:?}");
    assert_eq!(bytes_at(&store, app_path!("/docs/a.txt")).await, ORIGINAL);
    assert_eq!(
        bytes_at(&store, app_path!("/docs/a (recovered).txt")).await,
        b"an earlier one"
    );
}
