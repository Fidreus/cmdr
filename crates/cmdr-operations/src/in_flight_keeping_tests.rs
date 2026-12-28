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

/// A ledger with a log in `dir`, and the record of an original it holds aside.
async fn an_original_aside(dir: &TestDir) -> (Ledger, WriteOperationState, TrackedRecord<AppPathBuf>) {
    let ledger = Ledger::recording_in(dir);
    let state = TestOperations::new().new_operation_state(Duration::from_millis(50));
    let state = state.with_in_flight_ledger(ledger.clone());
    let kind = ItemKind::VolumeAside {
        destination: app_path!("/docs/a.txt").to_owned(),
    };
    let home = VolumeHome::new(&test_volume_id(NAS));
    let (tracked, _) = track_in(&state, home, kind, aside()).await;
    (ledger, state, tracked)
}

/// How many records a build from before `turn` and `kept_name` makes of `dir`'s log: it reads each
/// line without them, so two that differ in nothing else are one record to it.
fn read_by_an_earlier_build(dir: &TestDir) -> usize {
    let log = std::fs::read_to_string(dir.join(STORE_FILENAME)).expect("the log");
    let mut live = BTreeSet::new();
    for line in log.lines() {
        let (op, json) = line.split_at(2);
        let mut record: serde_json::Value = serde_json::from_str(json).expect("a record");
        let fields = record.as_object_mut().expect("an object");
        fields.remove("turn");
        fields.remove("kept_name");
        match op {
            "A2" => live.insert(record.to_string()),
            _ => live.remove(&record.to_string()),
        };
    }
    live.len()
}

/// ❗ Whoever goes back to an earlier build still has the original on record, whichever names were
/// tried for it: that build would otherwise never look at it again.
#[tokio::test(flavor = "multi_thread")]
async fn an_earlier_build_still_reads_the_record_of_an_original_a_name_was_tried_for() {
    let dir = TestDir::new("ledger-keeping-earlier-build");
    let (_ledger, state, mut tracked) = an_original_aside(&dir).await;
    {
        let keeping = Keeping::of(&state, &mut tracked);
        for name in [Some("a (recovered).txt"), Some("a (recovered) (1).txt"), None] {
            keeping.at(name.map(str::to_owned)).await;
            assert_eq!(read_by_an_earlier_build(&dir), 1, "after {name:?}");
            assert_eq!(Ledger::replay_log(&dir), [keeping.record()], "after {name:?}");
        }
    }
    retire(&state, &tracked);
    Ledger::of(&state).flush_log();
    assert_eq!(read_by_an_earlier_build(&dir), 0);
}

/// A full disk can take the line that names the place and refuse the one that retires the record
/// without it. The item may be there by then, so the one that names the last place tried counts.
#[tokio::test(flavor = "multi_thread")]
async fn of_a_record_with_and_without_its_name_the_named_one_counts() {
    let dir = TestDir::new("ledger-keeping-both");
    let (ledger, _state, tracked) = an_original_aside(&dir).await;
    let Record::Tracked(item) = &tracked.record else {
        panic!("an aside");
    };
    let named = |name: &str| {
        let kept_name = Some(name.to_owned());
        Record::Tracked(TrackedItem {
            kept_name,
            ..item.clone()
        })
    };
    let last = named("a (recovered) (1).txt");
    let all = vec![tracked.record.clone(), last.clone(), named("a (recovered).txt")];
    ledger.store().recorded.extend(all.iter().cloned());
    for order in [all.clone(), all.into_iter().rev().collect()] {
        assert_eq!(sweep::without_superseded(&ledger, order), std::slice::from_ref(&last));
    }
}

/// ❗ A temp that became a landing can be the only copy, also where another sweep has the landing's
/// record in hand (a folder listing takes the landings alone).
#[test]
fn a_temp_is_no_temp_while_its_landing_is_on_record() {
    let ledger = Ledger::for_test();
    let home = VolumeHome::new(&test_volume_id(NAS));
    let path = app_path!("/docs/a.txt.cmdr-tmp-1");
    let temp = volume_record(&home, ItemKind::Temp, path);
    let landing = ItemKind::Landing {
        destination: app_path!("/docs/a.txt").to_owned(),
        expected_size: 3,
    };
    ledger.defer(vec![temp.clone(), volume_record(&home, landing, path)]);

    assert_eq!(sweep::without_superseded(&ledger, vec![temp]), []);
}
