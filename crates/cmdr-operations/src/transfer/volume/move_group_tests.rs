//! A move off a server clears a folder's originals side by side (#2542). One of them being slow,
//! busy, or cut off costs none of the others: each goes on its own answer, right after it, and the
//! history says which ones went.

use std::collections::BTreeMap;
use std::path::Path;

use super::super::round_trips::{RoundTrips, Step};
use super::super::watched_source::WatchedSource;
use super::sweep_stop_tests::{MoveRun, save};
use super::*;
use crate::OperationIntent;
use crate::testing::app_path_buf;
use crate::transfer::outage_volume_test_support::{OutageVolume, RenameDrop};
use crate::types::ConflictResolution;
use cmdr_operation_log::types::SkipReason;

const MANY: usize = 6;
/// Far more turns than any other request takes.
const LONG: usize = 1_000;

fn in_many(n: usize) -> String {
    format!("/d/many/f{n}.txt")
}

/// The usual tree plus [`MANY`] files in one folder, on a server `far` makes of it, and what it held.
async fn run_from(
    files: usize,
    far: impl FnOnce(Arc<dyn Volume>) -> RoundTrips,
) -> (MoveRun, Arc<RoundTrips>, BTreeMap<String, Vec<u8>>) {
    let mut run = MoveRun::of(None).await;
    run.memory
        .create_directory(&app_path_buf("/d/many"))
        .await
        .expect("a folder");
    for n in 0..files {
        save(&run.memory, &in_many(n), format!("file {n}").as_bytes()).await;
    }
    let before = MoveRun::files_on(&run.memory).await;
    let server = Arc::new(far(Arc::clone(&run.memory) as Arc<dyn Volume>));
    run.source = WatchedSource::batching(Arc::clone(&server) as Arc<dyn Volume>, None);
    (run, server, before)
}

/// What the history of a move that left `left` of `before` has to list.
fn gone_of(before: &BTreeMap<String, Vec<u8>>, left: &BTreeMap<String, Vec<u8>>) -> Vec<(String, String)> {
    let gone = before.keys().filter(|path| !left.contains_key(*path));
    gone.map(|path| (path.clone(), path.clone())).collect()
}

/// As many as the server takes at a time, 16 at most, and one on a phone. Each folder goes once all
/// its files are through (`most_at_once_in` holds the log to that).
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn as_many_go_at_once_as_the_server_takes() {
    for (at_once, phone, expected) in [(1, false, 1), (4, false, 4), (32, false, 16), (32, true, 1)] {
        let (run, server, _) = run_from(40, |inner| {
            let server = RoundTrips::to(inner, at_once);
            if phone { server.like_a_phone() } else { server }
        })
        .await;

        run.watched(ConflictResolution::Stop, |_, _| {})
            .await
            .expect("it moves");

        let what = format!("{at_once} at once, a phone: {phone}");
        assert_eq!(server.most_at_once_in("/d/many"), expected, "{what}");
        assert!(MoveRun::files_on(&run.memory).await.is_empty(), "{what}");
    }
}

/// ❗ A file goes on its own answer, right after it. If the group waited for its slowest answer, the
/// others' would be as old as that one took, and a save in that time would be lost.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_slow_answer_about_one_file_ages_no_other_files_answer() {
    const SLOW: &str = "/d/many/f5.txt";
    let (run, server, _) = run_from(MANY, |inner| RoundTrips::to(inner, 32).slow_to_answer_for(SLOW, LONG)).await;

    run.watched(ConflictResolution::Stop, |_, _| {})
        .await
        .expect("it moves");

    let log = server.log();
    let place = |step: Step, path: &str| log.iter().position(|(at, of)| *at == step && of == path);
    let answered = place(Step::Answered, SLOW).expect("it answered");
    for n in 0..MANY - 1 {
        assert!(
            place(Step::Asked, SLOW) < place(Step::Went, &in_many(n))
                && place(Step::Went, &in_many(n)) < Some(answered),
            "f{n} was gone while the slow one was still asked about: {log:?}"
        );
    }
}

/// A file somebody saves while the ones beside it go stays, whenever the save comes before its own
/// look. The rest go.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_file_saved_while_its_neighbors_go_stays() {
    const SAVED: &str = "/d/many/f5.txt";
    let (run, server, before) = run_from(MANY, |inner| RoundTrips::to(inner, 32).slow_to_answer_for(SAVED, LONG)).await;
    let memory = Arc::clone(&run.memory);
    server.watch(move |_, step, path| {
        use futures_util::FutureExt;
        if step == Step::Went && path == in_many(0) {
            save(&memory, SAVED, b"saved meanwhile").now_or_never().expect("ready");
        }
    });

    run.watched(ConflictResolution::Stop, |_, _| {})
        .await
        .expect("it moves");

    let left = MoveRun::files_on(&run.memory).await;
    assert_eq!(left, BTreeMap::from([(SAVED.to_string(), b"saved meanwhile".to_vec())]));
    assert_eq!(MoveRun::files_on(&run.dest).await, before, "every copy landed");
    let complete = run.events.complete.lock_ignore_poison();
    let stayed = complete[0].appeared_during_move.as_ref().expect("the kept one is news");
    assert_eq!((stayed.changed_count, stayed.unproven_count), (1, 0));
}

/// A server that locks while it deletes answers "in use" to the files beside the one it's on. That
/// says nothing about them, so each is tried again by itself.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_server_that_is_busy_with_one_delete_keeps_none_of_the_others() {
    let (run, server, before) = run_from(MANY, |inner| RoundTrips::to(inner, 32).deleting_one_at_a_time()).await;

    run.watched(ConflictResolution::Stop, |_, _| {})
        .await
        .expect("it moves");

    let sent = server.log().iter().filter(|(step, _)| *step == Step::Sent).count();
    assert!(sent > before.len(), "precondition: it turned some down");
    assert!(MoveRun::files_on(&run.memory).await.is_empty());
    assert!(!run.memory.exists(&app_path_buf("/d")).await);
    assert_eq!(run.journaled_files(), gone_of(&before, &BTreeMap::new()));
}

/// Cancelled at every step of every request in turn: no delete is sent after it, the ones that were
/// out are in the history like the rest, nothing else is, and the undo brings exactly those home.
async fn a_cancel_at_any_step_of_a_group_sends_no_more_and_undoes(part: usize) {
    let mut with_others_out = 0;
    for after in (part..).step_by(PARTS) {
        let (run, server, before) = run_from(MANY, |inner| RoundTrips::to(inner, 4)).await;
        // Counted from the first original on its way, after every copy.
        let first = Arc::new(std::sync::OnceLock::new());
        let state = Arc::new(std::sync::OnceLock::new());
        let cancelled = Arc::new(std::sync::OnceLock::new());
        let (noted, stops) = (Arc::clone(&state), Arc::clone(&cancelled));
        server.watch(move |index, step, _| {
            if step == Step::Sent {
                let _ = first.set(index);
            }
            if first.get().is_some_and(|first| index == first + after) {
                let state: &Arc<WriteOperationState> = noted.get().expect("the move looked at its source first");
                state.intent().set_for_test(OperationIntent::Stopped);
                let _ = stops.set(index);
            }
        });

        let ended = run
            .watched(ConflictResolution::Stop, move |running, _| {
                let _ = state.set(Arc::clone(running));
            })
            .await;

        let Some(&cancelled) = cancelled.get() else {
            assert!(ended.is_ok(), "nothing stopped it");
            break;
        };
        let what = format!("cancelled at step {after} after the first delete");
        let log = server.log();
        let late: Vec<_> = log[cancelled + 1..]
            .iter()
            .filter(|(step, _)| *step == Step::Sent)
            .collect();
        assert!(late.is_empty(), "{what}: {late:?}");
        let steps = |wanted: Step| log[..=cancelled].iter().filter(|(step, _)| *step == wanted).count();
        with_others_out += usize::from(steps(Step::Sent) > steps(Step::Went) + 1);
        assert_eq!(MoveRun::files_on(&run.dest).await, before, "{what}: every copy stays");
        let left = MoveRun::files_on(&run.memory).await;
        assert_eq!(
            run.journaled_files(),
            gone_of(&before, &left),
            "{what}: the history lists what went"
        );
        assert_eq!(ended.is_ok(), left.is_empty(), "{what}: {ended:?}");

        let report = run.undo().await;

        assert_eq!(report.skipped, 0, "{what}: {report:?}");
        assert_eq!(MoveRun::files_on(&run.memory).await, before, "{what}: all home");
    }
    assert!(
        part != 1 || with_others_out > 0,
        "precondition: some of the cancels came with several deletes out"
    );
}

/// Paused at every step of every request in turn, with a save over an original whose delete isn't out
/// yet: the saved one stays, each other goes once, and the undo brings those home without touching the
/// save. On one thread, so turns count for time.
async fn a_pause_at_any_step_of_a_group_is_no_answer_about_what_waits(part: usize) {
    use futures_util::FutureExt;

    const SAVED: &[u8] = b"saved while it was paused";
    let mut with_others_out = 0;
    for after in (part..).step_by(PARTS) {
        let (run, server, before) = run_from(MANY, |inner| RoundTrips::to(inner, 4)).await;
        let state = Arc::new(std::sync::OnceLock::new());
        // The step it was paused at, and the file saved over meanwhile.
        let paused = Arc::new(std::sync::OnceLock::new());
        let (noted, pauses, memory) = (Arc::clone(&state), Arc::clone(&paused), Arc::clone(&run.memory));
        let first = std::sync::OnceLock::new();
        let sent = std::sync::Mutex::new(Vec::new());
        server.watch(move |index, step, path| {
            let mut sent = sent.lock_ignore_poison();
            if step == Step::Sent {
                let _ = first.set(index);
                sent.push(path.to_string());
            }
            if first.get().is_none_or(|first| index != first + after) {
                return;
            }
            let state: &Arc<WriteOperationState> = noted.get().expect("the move looked at its source first");
            state.pause_gate.pause();
            let waits = (0..MANY).map(in_many).find(|path| !sent.contains(path));
            if let Some(path) = &waits {
                save(&memory, path, SAVED).now_or_never().expect("ready");
            }
            let _ = pauses.set((index, waits));
            // ❗ Once every answer on its way is in, as a click comes. One that arrives after the Resume
            // is as old as its own trip, pause or no pause.
            let gate = Arc::clone(&state.pause_gate);
            tokio::spawn(async move {
                for _ in 0..LONG / 10 {
                    tokio::task::yield_now().await;
                }
                gate.resume();
            });
        });

        let ended = run
            .watched(ConflictResolution::Stop, move |running, _| {
                let _ = state.set(Arc::clone(running));
            })
            .await;

        let Some((index, saved)) = paused.get() else {
            assert!(ended.is_ok(), "nothing paused it");
            break;
        };
        let what = format!("paused at step {after} after the first delete, {saved:?} saved meanwhile");
        assert!(ended.is_ok(), "{what}: {ended:?}");
        let log = server.log();
        let steps = |wanted: Step| log[..=*index].iter().filter(|(step, _)| *step == wanted).count();
        with_others_out += usize::from(saved.is_some() && steps(Step::Sent) > steps(Step::Went) + 1);
        let stays: BTreeMap<String, Vec<u8>> = saved.iter().map(|path| (path.clone(), SAVED.to_vec())).collect();
        let left = MoveRun::files_on(&run.memory).await;
        assert_eq!(left, stays, "{what}: only the save stays");
        // The saved one's copy landed too, so it has its row, and the undo finds its place taken.
        assert_eq!(
            run.journaled_files(),
            gone_of(&before, &BTreeMap::new()),
            "{what}: each file once"
        );

        let report = run.undo().await;

        let taken = report
            .skips
            .iter()
            .find(|group| group.reason == SkipReason::RestoreTargetOccupied);
        assert_eq!(
            taken.map(|group| group.count),
            saved.is_some().then_some(1),
            "{what}: {report:?}"
        );
        let still_landed: Vec<String> = MoveRun::files_on(&run.dest).await.into_keys().collect();
        assert_eq!(still_landed, Vec::from_iter(saved.clone()), "{what}");
        let mut home = before;
        home.extend(stays);
        assert_eq!(
            MoveRun::files_on(&run.memory).await,
            home,
            "{what}: home, the save untouched"
        );
    }
    assert!(
        part != 1 || with_others_out > 0,
        "precondition: some of the pauses came with several deletes out and a file waiting"
    );
}

/// The connection drops with several deletes out, and the server had performed one of them. The
/// sweep waits and starts over: everything goes, and the history has each file once.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_drop_with_several_deletes_out_is_waited_out() {
    for drop in [RenameDrop::BeforeTheServerSeesIt, RenameDrop::AfterTheServerPerformsIt] {
        let (mut run, _, before) = run_from(MANY, |inner| RoundTrips::to(inner, 1)).await;
        let share = OutageVolume::forwarding(Arc::clone(&run.memory), "move-group-drop");
        share.drop_at_delete_of(Path::new("/d/many/f2.txt"), drop);
        let server = Arc::new(RoundTrips::to(Arc::clone(&share) as Arc<dyn Volume>, 32));
        run.source = WatchedSource::batching(Arc::clone(&server) as Arc<dyn Volume>, None);
        let back = Arc::clone(&share);
        server.watch(move |_, step, path| {
            if step == Step::Went && path == "/d/many/f2.txt" {
                back.become_reachable();
            }
        });

        run.watched(ConflictResolution::Stop, |_, _| {})
            .await
            .expect("a share that comes back costs nothing");

        assert!(share.reconnect_attempts() >= 1, "precondition: it dropped");
        assert!(server.most_at_once_in("/d/many") > 1, "precondition: others were out");
        assert!(MoveRun::files_on(&run.memory).await.is_empty());
        assert_eq!(MoveRun::files_on(&run.dest).await, before);
        assert_eq!(run.journaled_files(), gone_of(&before, &BTreeMap::new()));
    }
}

/// The tests that go through every step are cut in parts, each a test of its own that takes every
/// `PARTS`th step: a whole move and its undo per step is more than a slow Windows machine does in one
/// test's 8 seconds.
/// The steps come in the same order each time, so part 1 alone shows that some stops come with
/// several deletes out.
const PARTS: usize = 5;

macro_rules! parts {
    ($($part:ident = $number:literal),+ $(,)?) => {
        mod every_step {
            $(mod $part {
                #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
                async fn a_cancel_at_any_step_of_a_group() {
                    super::super::a_cancel_at_any_step_of_a_group_sends_no_more_and_undoes($number).await;
                }

                #[tokio::test]
                async fn a_pause_at_any_step_of_a_group() {
                    super::super::a_pause_at_any_step_of_a_group_is_no_answer_about_what_waits($number).await;
                }
            })+
        }
        const _: () = assert!([$($number),+].len() == PARTS);
    };
}

parts!(part_0 = 0, part_1 = 1, part_2 = 2, part_3 = 3, part_4 = 4);
