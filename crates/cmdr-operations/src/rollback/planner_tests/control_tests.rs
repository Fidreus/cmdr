//! What a reversal does while it's RUNNING: how it reports, how it parks, and
//! what it leaves behind when it's stopped inside one large file.
//!
//! `tests.rs` pins what a reversal decides (the per-kind inverse, the snapshot
//! recheck, the never-overwrite restore, the typed skip reasons). These pin the
//! live behavior around those decisions, which is the pair
//! `execute_rollback` + `cmdr_operations::rollback::ReversalRunner` working
//! together.
//!
//! **Timing comes from the machinery, never from a sleep.** A reversal of
//! in-memory volumes is over inside one poll, so a test about a reversal IN
//! PROGRESS would be racing it. Two hooks open a real window: `InMemoryVolume`'s
//! `with_read_chunk_delay` (each read chunk takes time, so a restore spends
//! measurable time INSIDE one file), and the rig's rollback pace
//! (`rig.pacing`, the per-item pause the E2E throttle rides, for a reversal
//! whose items are deletes and stream nothing). The waits are still on STATE (a frame that arrived, bytes that
//! moved), never on a clock.
//!
//! **Cancel and pause go through the public calls**, never the intent atom:
//! `Reversal::stop` / `pause` / `resume` are `cancel_write_operation` and the
//! live half of `pause_operation` / `resume_operation`, by operation id.

use cmdr_fs::app_path;
use cmdr_fs::app_path::AppPath;
use cmdr_operation_log::types::OperationId;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

use super::test_support::*;
use cmdr_fs::testing::wait_until_async;
use cmdr_fs::volume::{InMemoryVolume, Volume, VolumeError};
use cmdr_operation_log::rollback::{
    ActRefusal, InverseAct, RollbackProgress, RollbackRunner, execute_rollback, rollback_operation,
};
use cmdr_operation_log::types::{ExecutionStatus, Initiator, ItemOutcome, OpKind, RollbackState};

/// Long enough that a six-item restore can't outrun a poll, short enough that the
/// suite stays in the tens of milliseconds.
const CHUNK_DELAY: Duration = Duration::from_millis(15);

/// The per-item pace for a reversal that streams nothing, so a pause has an item
/// boundary to land on.
const ITEM_PACE_MS: u64 = 15;

/// How long a "it isn't moving" window runs. A generous multiple of the per-item
/// pace, so an unparked reversal would have finished several items inside it.
const HELD_WINDOW: Duration = Duration::from_millis(ITEM_PACE_MS * 5);

const PATIENCE: Duration = Duration::from_secs(10);

/// The bytes of one seeded file. One chunk each, so the per-chunk delay is also
/// a per-ITEM delay.
const FILE_BYTES: usize = 32;

/// A rig whose files sit on `dst` as the copies a COPY left there: reversing it
/// is a run of deletes, which stream nothing.
async fn copied_onto(count: usize) -> (Rig, Arc<InMemoryVolume>) {
    let rig = Rig::new();
    let dst = Arc::new(InMemoryVolume::new("Dst"));
    let mut units = Vec::new();
    for i in 0..count {
        let path = format!("/f{i}.txt");
        put(&dst, &path, &[b'x'; FILE_BYTES]).await;
        units.push(file_unit(i as i64, "src", &path, "dst", &path, FILE_BYTES as i64));
    }
    rig.register("src", Arc::new(InMemoryVolume::new("Src")));
    rig.register("dst", Arc::clone(&dst));
    rig.seed(
        "op",
        OpKind::Copy,
        "src",
        Some("dst"),
        RollbackState::Rollbackable,
        units,
    );
    rig.put_originals("op").await;
    (rig, dst)
}

/// How many of `count` copies the reversal has removed.
async fn removed(dst: &InMemoryVolume, count: usize) -> usize {
    let mut gone = 0;
    for i in 0..count {
        if !exists(dst, &format!("/f{i}.txt")).await {
            gone += 1;
        }
    }
    gone
}

/// A rig whose files sit on `dst` and belong back on `src`: the state a
/// cross-volume MOVE leaves behind, and the one whose reversal streams bytes.
async fn moved_across(count: usize, chunk_delay: Duration) -> (Rig, Arc<InMemoryVolume>, Arc<InMemoryVolume>) {
    let rig = Rig::new();
    let src = Arc::new(InMemoryVolume::new("Src"));
    let dst = Arc::new(InMemoryVolume::new("Dst").with_read_chunk_delay(chunk_delay));
    let mut units = Vec::new();
    for i in 0..count {
        let path = format!("/f{i}.txt");
        put(&dst, &path, &[b'x'; FILE_BYTES]).await;
        units.push(file_unit(i as i64, "src", &path, "dst", &path, FILE_BYTES as i64));
    }
    rig.register("src", Arc::clone(&src));
    rig.register("dst", Arc::clone(&dst));
    rig.seed(
        "op",
        OpKind::Move,
        "src",
        Some("dst"),
        RollbackState::Rollbackable,
        units,
    );
    (rig, src, dst)
}

/// How many of `count` files have made it back to `src`.
async fn restored(src: &InMemoryVolume, count: usize) -> usize {
    let mut back = 0;
    for i in 0..count {
        if exists(src, &format!("/f{i}.txt")).await {
            back += 1;
        }
    }
    back
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn progress_runs_forward_from_the_journal_totals_and_reaches_them() {
    // A reversal launched from history opens a FRESH bar, so it counts UP. (The
    // in-flight rollback of a cancelled copy drains a bar that's already full;
    // that's a different bar, and it stays as it is.)
    let count = 4;
    let (rig, src, _dst) = moved_across(count, Duration::ZERO).await;
    let reversal = rig.reversal("rollback-progress");

    let report = rig.rollback_driven_by("op", "inv-1", &reversal).await;
    assert_eq!(report.reversed, count as u64);
    assert_eq!(restored(&src, count).await, count);

    let frames = reversal.frames();
    assert!(!frames.is_empty(), "a reversal must report progress");
    // No scanning phase: the totals come off the journal, so the FIRST frame
    // already knows how big the job is.
    let first = &frames[0];
    assert_eq!(first.files_total, count, "the first frame already carries the total");
    assert_eq!(first.bytes_total, (count * FILE_BYTES) as u64);
    assert_eq!(first.files_done, 0, "and starts at nothing done");

    for pair in frames.windows(2) {
        assert!(
            pair[1].files_done >= pair[0].files_done && pair[1].bytes_done >= pair[0].bytes_done,
            "progress must never go backwards: {} then {}",
            pair[0].files_done,
            pair[1].files_done
        );
    }

    let last = frames.last().expect("frames is not empty");
    assert_eq!(last.files_done, count, "the bar ends where the work ended");
    assert_eq!(last.bytes_done, (count * FILE_BYTES) as u64);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_paused_reversal_stops_advancing_and_resumes_where_it_left_off() {
    // A COPY undo on purpose: every item is a delete, so the loop's own pause gate
    // is the ONLY thing that can park it — nothing streams, so the streaming
    // layer's between-chunks checkpoint never gets a say. That's exactly the shape
    // the history dialog's Roll back takes, and the shape a missing item-boundary
    // gate would run straight through.
    let count = 6;
    let (rig, dst) = copied_onto(count).await;
    rig.pacing.set_rollback_pace(Some(Duration::from_millis(ITEM_PACE_MS)));
    let reversal = rig.reversal("rollback-pause");

    let (report, ()) = tokio::join!(rig.rollback_driven_by("op", "inv-1", &reversal), async {
        // Wait for the reversal to be genuinely under way, so the pause lands in
        // the middle rather than before the first item.
        wait_until_async(PATIENCE, "the reversal to remove its first copy", || {
            reversal.frames().last().is_some_and(|frame| frame.files_done >= 1)
        })
        .await;
        reversal.pause();

        // The item already past the gate runs to its end; the pause takes hold at
        // the NEXT boundary, like every other driver's does. Give that one item its
        // pace before sampling, so what's measured is the park and not the item the
        // click landed inside.
        // allowed-test-sleep: letting the in-flight item finish; nothing signals "the last act returned".
        tokio::time::sleep(Duration::from_millis(ITEM_PACE_MS * 2)).await;
        let held = removed(&dst, count).await;
        assert!(held < count, "the pause has to land while there's still work left");
        // The one place waiting IS the assertion: an unparked reversal would clear
        // several more items inside this window.
        // allowed-test-sleep: negative assertion over a window; a park exposes no "I am parked" signal.
        tokio::time::sleep(HELD_WINDOW).await;
        assert_eq!(
            removed(&dst, count).await,
            held,
            "a paused reversal must not remove another file"
        );

        reversal.resume();
    });

    // Resumed where it parked rather than restarted: it finishes the whole set,
    // and nothing was reversed twice.
    assert_eq!(report.final_state, RollbackState::RolledBack);
    assert_eq!(report.reversed, count as u64);
    assert!(!report.canceled);
    assert_eq!(removed(&dst, count).await, count);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_reversal_stopped_after_it_removed_something_lands_partly_rolled_back() {
    // The state the Cancel button on a running rollback has to land on: some
    // items came back, the rest never will on this pass, and the journal says so
    // in the ONE state the history row already words and already offers to
    // finish. `resolve_final_state` pins the mapping; this pins that a live stop
    // reaches it and persists it.
    let count = 6;
    let (rig, dst) = copied_onto(count).await;
    rig.pacing.set_rollback_pace(Some(Duration::from_millis(ITEM_PACE_MS)));
    let reversal = rig.reversal("rollback-stop-midway");

    let (report, ()) = tokio::join!(rig.rollback_driven_by("op", "inv-1", &reversal), async {
        wait_until_async(PATIENCE, "the reversal to remove its first copy", || {
            reversal.frames().last().is_some_and(|frame| frame.files_done >= 1)
        })
        .await;
        reversal.stop();
    });

    assert!(report.canceled, "the stop must be observed");
    assert!(
        report.stopped_early,
        "so its message can say that the counts leave some out"
    );
    assert!(report.reversed >= 1, "it removed something before it was stopped");
    assert!(report.reversed < count as u64, "and it stopped before the last item");
    assert_eq!(report.final_state, RollbackState::PartiallyRolledBack);
    assert_eq!(
        rig.read_op("op").rollback_state,
        RollbackState::PartiallyRolledBack,
        "the row a reopened history dialog reads says so too"
    );
    assert!(
        !rig.read_op("op").nothing_rolled_back,
        "something came back before the stop"
    );

    // What it didn't reach is still on disk, so finishing has something to do.
    assert!(removed(&dst, count).await < count);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn stopping_inside_one_large_file_leaves_no_partial_and_loses_nothing() {
    // One file big enough to span many chunks, so the stop lands mid-stream.
    let bytes = vec![b'x'; 8 * 64 * 1024];
    let rig = Rig::new();
    let src = Arc::new(InMemoryVolume::new("Src"));
    let dst = Arc::new(InMemoryVolume::new("Dst").with_read_chunk_delay(CHUNK_DELAY));
    put(&dst, "/big.dat", &bytes).await;
    rig.register("src", Arc::clone(&src));
    rig.register("dst", Arc::clone(&dst));
    rig.seed(
        "op",
        OpKind::Move,
        "src",
        Some("dst"),
        RollbackState::Rollbackable,
        vec![file_unit(0, "src", "/big.dat", "dst", "/big.dat", bytes.len() as i64)],
    );
    let reversal = rig.reversal("rollback-midfile-stop");

    let (report, ()) = tokio::join!(rig.rollback_driven_by("op", "inv-1", &reversal), async {
        // INSIDE the file: some of its bytes have moved and not all of them.
        wait_until_async(PATIENCE, "the restore to get part-way through the file", || {
            reversal
                .frames()
                .iter()
                .any(|frame| frame.bytes_done > 0 && frame.bytes_done < frame.bytes_total)
        })
        .await;
        reversal.stop();
    });

    assert!(report.canceled, "the stop must be observed inside the file");
    assert_eq!(report.reversed, 0, "the file never finished coming back");
    assert_eq!(
        report.final_state,
        RollbackState::Rollbackable,
        "nothing reversed ⇒ a clean retry"
    );

    // Whichever side holds the file holds ALL of it, and nothing half-written
    // survives on the other. This is the property `cross_volume_restore` couldn't
    // offer: its callback never answered "stop", so the file copied in full first.
    assert_eq!(
        read(&dst, "/big.dat").await,
        bytes,
        "the file is untouched where it was"
    );
    assert!(
        !exists(&src, "/big.dat").await,
        "no partial at the restore target: the staged bytes were abandoned"
    );
    let leftovers = src
        .list_directory(app_path!("/"), None)
        .await
        .expect("list the restore target's folder");
    assert!(
        leftovers.is_empty(),
        "the abandoned staging temp must be gone too, found {leftovers:?}"
    );
}

/// A runner that removes what it's told to and stops the run the moment the
/// directory sweep asks for a SECOND folder.
///
/// The sweep is the one phase with no throttle hook, no bytes to watch, and no
/// progress frames, so there's no window to press stop in from outside. Stopping
/// from INSIDE an act puts the click exactly where it has to be noticed. What's
/// under test here is the planner's polling, not the executor, so a stub is the
/// honest double.
struct StopAfterOneDir {
    dirs_removed: AtomicUsize,
}

impl RollbackRunner for StopAfterOneDir {
    fn perform<'a>(
        &'a self,
        act: InverseAct<'a>,
    ) -> std::pin::Pin<Box<dyn Future<Output = Result<(), ActRefusal>> + Send + 'a>> {
        Box::pin(async move {
            match act {
                InverseAct::RemoveDir { volume, path } => {
                    self.dirs_removed.fetch_add(1, Ordering::SeqCst);
                    Ok(volume.delete(path).await?)
                }
                InverseAct::RemoveFile { volume, path } => Ok(volume.delete(path).await?),
                InverseAct::Restore { .. }
                | InverseAct::RemoveMovedCopy { .. }
                | InverseAct::RemoveWaitingCopy { .. }
                | InverseAct::WriteXattr { .. }
                | InverseAct::WriteAttributes { .. }
                | InverseAct::RestoreOriginal { .. } => Err(VolumeError::NotSupported.into()),
            }
        })
    }

    fn should_stop(&self) -> bool {
        self.dirs_removed.load(Ordering::SeqCst) >= 1
    }

    fn wait_while_paused(&self) -> std::pin::Pin<Box<dyn Future<Output = ()> + Send + '_>> {
        Box::pin(std::future::ready(()))
    }

    fn report_progress(&self, _progress: RollbackProgress<'_>) {}
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_stop_during_the_directory_sweep_ends_the_run() {
    // The deferred-directory phase polls the stop too. Without that, a reversal of
    // a directory-heavy operation would keep removing folders after the click, and
    // the file loop's check would never get another look-in: by then it's done.
    let rig = Rig::new();
    let dst = Arc::new(InMemoryVolume::new("Dst"));
    mkdir(&dst, "/outer").await;
    mkdir(&dst, "/outer/inner").await;
    rig.register("src", Arc::new(InMemoryVolume::new("Src")));
    rig.register("dst", Arc::clone(&dst));
    rig.seed(
        "op",
        OpKind::Copy,
        "src",
        Some("dst"),
        RollbackState::Rollbackable,
        vec![dir_unit(0, "dst", "/outer"), dir_unit(1, "dst", "/outer/inner")],
    );

    let runner = StopAfterOneDir {
        dirs_removed: AtomicUsize::new(0),
    };
    let original = rig.read_op("op");
    let report = execute_rollback(
        &rig.vm,
        &rig.writer,
        &original,
        &OperationId::from_wire("inv-1"),
        Initiator::User,
        &runner,
    )
    .await;

    assert!(report.canceled, "the sweep must notice the stop");
    assert_eq!(report.reversed, 1, "the folder it was already removing still counts");
    assert!(
        exists(&dst, "/outer").await,
        "a stopped sweep removes no further folders"
    );
    assert!(!exists(&dst, "/outer/inner").await, "deepest-first: that one went");
}

/// A person pressed Roll back, but the record says who started the question: what a tool's reversal
/// did stays findable as that tool's.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_inverse_row_records_the_initiator_it_was_given() {
    for initiator in [Initiator::User, Initiator::AiClient, Initiator::Agent] {
        let (rig, _dst) = copied_onto(1).await;
        let reversal = rig.reversal("rollback");
        let original = rig.read_op("op");

        execute_rollback(
            &rig.vm,
            &rig.writer,
            &original,
            &OperationId::from_wire("inv-1"),
            initiator,
            reversal.runner(),
        )
        .await;

        assert_eq!(rig.read_op("inv-1").initiator, initiator);
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_dispatch_names_where_the_reversal_will_act() {
    // The queue row would otherwise be nameless while it works. The name is read
    // off the NEWEST journal row at dispatch — one row, never the list.

    // A copy undo removes things and puts nothing anywhere, and its newest row is
    // the directory it created: that folder IS what the undo cleans.
    let rig = Rig::new();
    let dst = Arc::new(InMemoryVolume::new("Dst"));
    put(&dst, "/landed/f.txt", &[b'x'; FILE_BYTES]).await;
    rig.register("src", Arc::new(InMemoryVolume::new("Src")));
    rig.register("dst", Arc::clone(&dst));
    rig.seed(
        "copy-op",
        OpKind::Copy,
        "src",
        Some("dst"),
        RollbackState::Rollbackable,
        vec![
            file_unit(0, "src", "/f.txt", "dst", "/landed/f.txt", FILE_BYTES as i64),
            dir_unit(1, "dst", "/landed"),
        ],
    );
    let plan =
        rollback_operation(&rig.vm, &rig.writer, &OperationId::from_wire("copy-op"), |_plan| Ok(())).expect("dispatch");
    assert_eq!(plan.summary.from.as_deref(), Some("/landed"));
    assert_eq!(plan.summary.to, None, "a removal has nowhere to put anything");

    // A cross-volume move creates its destination folders the way a copy does, and
    // its undo takes them away again: the newest row is one, so nothing goes back.
    rig.seed(
        "move-op",
        OpKind::Move,
        "src",
        Some("dst"),
        RollbackState::Rollbackable,
        vec![
            file_unit(0, "src", "/f.txt", "dst", "/landed/f.txt", FILE_BYTES as i64),
            dir_unit(1, "dst", "/landed"),
        ],
    );
    let plan =
        rollback_operation(&rig.vm, &rig.writer, &OperationId::from_wire("move-op"), |_plan| Ok(())).expect("dispatch");
    assert_eq!(plan.summary.from.as_deref(), Some("/landed"));
    assert_eq!(plan.summary.to, None, "a created folder is removed, never moved back");

    // A move undo takes items FROM where they landed and puts them back.
    let (rig, _src, _dst) = moved_across(1, Duration::ZERO).await;
    let plan =
        rollback_operation(&rig.vm, &rig.writer, &OperationId::from_wire("op"), |_plan| Ok(())).expect("dispatch");
    assert_eq!(plan.summary.from.as_deref(), Some("/"));
    assert_eq!(plan.summary.to.as_deref(), Some("/"));
}

/// Removes what it's told to, and wants to stop once it has removed `after` items.
struct StopAfterActs {
    after: usize,
    acts: AtomicUsize,
}

impl RollbackRunner for StopAfterActs {
    fn perform<'a>(
        &'a self,
        act: InverseAct<'a>,
    ) -> std::pin::Pin<Box<dyn Future<Output = Result<(), ActRefusal>> + Send + 'a>> {
        Box::pin(async move {
            match act {
                InverseAct::RemoveDir { volume, path } | InverseAct::RemoveFile { volume, path } => {
                    volume.delete(path).await?;
                    self.acts.fetch_add(1, Ordering::SeqCst);
                    Ok(())
                }
                _ => Err(VolumeError::NotSupported.into()),
            }
        })
    }

    fn should_stop(&self) -> bool {
        self.acts.load(Ordering::SeqCst) >= self.after
    }

    fn wait_while_paused(&self) -> std::pin::Pin<Box<dyn Future<Output = ()> + Send + '_>> {
        Box::pin(std::future::ready(()))
    }

    fn report_progress(&self, _progress: RollbackProgress<'_>) {}
}

/// An undo stopped before its first act, after each one, and after its last: the disk, what the
/// caller hears, the operation's state, the history's row, and the undo's own row all tell one
/// story, and the next undo takes up exactly the rest. One copy was saved over since, so the undo
/// leaves it (and its folder) both times.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_stop_at_any_moment_is_told_alike_everywhere_and_the_next_undo_takes_the_rest() {
    const TAKEN: [&str; 4] = ["/f4.txt", "/f3.txt", "/f1.txt", "/f0.txt"];
    for (saved_over, whole) in [(false, 6), (true, 5)] {
        for after in 0..=whole {
            let what = format!("stopped after {after} of {whole}, saved over: {saved_over}");
            let rig = Rig::new();
            let dst = Arc::new(InMemoryVolume::new("Dst"));
            rig.register("src", Arc::new(InMemoryVolume::new("Src")));
            rig.register("dst", Arc::clone(&dst));
            let mut units: Vec<_> = (0..5)
                .map(|i| file_unit(i, "src", &format!("/f{i}.txt"), "dst", &format!("/f{i}.txt"), 4))
                .collect();
            units.push(dir_unit(5, "dst", "/made"));
            rig.seed(
                "op",
                OpKind::Copy,
                "src",
                Some("dst"),
                RollbackState::Rollbackable,
                units,
            );
            rig.put_originals("op").await;
            for i in 0..5 {
                let bytes: &[u8] = if saved_over && i == 2 {
                    b"somebody's work"
                } else {
                    b"data"
                };
                put(&dst, &format!("/f{i}.txt"), bytes).await;
            }
            dst.create_directory(app_path!("/made")).await.expect("a folder");

            let runner = StopAfterActs {
                after,
                acts: AtomicUsize::new(0),
            };
            let original = rig.read_op("op");
            let inverse = OperationId::from_wire("inv-1");
            let report = execute_rollback(&rig.vm, &rig.writer, &original, &inverse, Initiator::User, &runner).await;
            rig.writer.flush_blocking().expect("flush");

            let mut gone = usize::from(!exists(&dst, "/made").await);
            for path in TAKEN.iter().chain(&["/f2.txt"]) {
                gone += usize::from(!exists(&dst, path).await);
            }
            assert_eq!(gone, after, "{what}: a stop lands right away");
            assert_eq!(report.reversed, after as u64, "{what}: the caller hears of what went");
            let finished = after == whole;
            assert_eq!(
                (report.canceled, report.stopped_early),
                (!finished, !finished),
                "{what}"
            );
            let expected = match (after, finished, saved_over) {
                (_, true, false) => RollbackState::RolledBack,
                (0, ..) => RollbackState::Rollbackable,
                _ => RollbackState::PartiallyRolledBack,
            };
            let row = rig.read_op("op");
            assert_eq!((report.final_state, row.rollback_state), (expected, expected), "{what}");
            assert!(!row.nothing_rolled_back, "{what}: only a partial undo can say so");
            let undo = rig.read_op("inv-1");
            let ending = if finished {
                ExecutionStatus::Done
            } else {
                ExecutionStatus::Canceled
            };
            assert_eq!(undo.execution_status, ending, "{what}");
            let written_back = rig
                .read_items("op")
                .iter()
                .filter(|item| item.outcome == ItemOutcome::RolledBack)
                .count();
            assert_eq!(written_back, after, "{what}: the history marks what went");

            if expected == RollbackState::RolledBack {
                continue;
            }
            let rest = rig.rollback_as("op", "inv-2").await;
            assert_eq!(
                rest.reversed,
                (whole - after) as u64,
                "{what}: the next one takes the rest: {rest:?}"
            );
            assert_eq!(rest.skipped, u64::from(saved_over), "{what}: {rest:?}");
            assert_eq!(
                exists(&dst, "/f2.txt").await,
                saved_over,
                "{what}: ❗ somebody's work stays"
            );
            assert_eq!(rig.read_op("op").rollback_state, rest.final_state, "{what}");
            assert!(!rest.stopped_early, "{what}");
        }
    }
}

/// Removes what it's told to, and somebody writes to the file while the undo looks for its tags.
struct WrittenToDuringTheLook(Arc<InMemoryVolume>);

impl RollbackRunner for WrittenToDuringTheLook {
    fn perform<'a>(
        &'a self,
        act: InverseAct<'a>,
    ) -> std::pin::Pin<Box<dyn Future<Output = Result<(), ActRefusal>> + Send + 'a>> {
        Box::pin(async move {
            match act {
                InverseAct::RemoveFile { volume, path } => Ok(volume.delete(path).await?),
                _ => Err(VolumeError::NotSupported.into()),
            }
        })
    }

    fn holds_beside_its_bytes<'a>(
        &'a self,
        _volume: &'a Arc<dyn Volume>,
        path: &'a AppPath,
    ) -> std::pin::Pin<Box<dyn Future<Output = Result<bool, VolumeError>> + Send + 'a>> {
        self.0.replace_file_from_outside(path, b"words".to_vec(), MT);
        Box::pin(std::future::ready(Ok(false)))
    }

    fn should_stop(&self) -> bool {
        false
    }

    fn wait_while_paused(&self) -> std::pin::Pin<Box<dyn Future<Output = ()> + Send + '_>> {
        Box::pin(std::future::ready(()))
    }

    fn report_progress(&self, _progress: RollbackProgress<'_>) {}
}

/// Looking for tags takes a round trip on a share, so the file's size is read again after it.
#[tokio::test]
async fn an_undo_keeps_a_new_file_that_was_written_to_while_it_looked() {
    let rig = Rig::new();
    let v = Arc::new(InMemoryVolume::new("V"));
    put(&v, "/new.txt", b"").await;
    rig.register("v", v.clone());
    rig.seed(
        "op",
        OpKind::CreateFile,
        "v",
        Some("v"),
        RollbackState::Rollbackable,
        vec![file_unit(0, "v", "/new.txt", "v", "/new.txt", 0)],
    );

    let original = rig.read_op("op");
    let inverse = OperationId::from_wire("inv");
    let runner = WrittenToDuringTheLook(Arc::clone(&v));
    let report = execute_rollback(&rig.vm, &rig.writer, &original, &inverse, Initiator::User, &runner).await;

    assert_eq!((report.reversed, report.skipped), (0, 1), "{report:?}");
    assert_eq!(read(&v, "/new.txt").await, b"words");
}
