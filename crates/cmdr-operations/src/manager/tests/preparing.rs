//! A start that has its id while its checks run (`../preparing.rs`): what `spawn_managed`, a Cancel,
//! and a pause make of it.

use super::reorder::{finish, hold, line, order_of};
use super::*;
use crate::event_sinks::{CollectorEventSink, OperationEventSink};
use cmdr_fs::ignore_poison::IgnorePoison;

fn reserve(engine: &TestOperations, label: &str) -> (OperationId, Arc<CollectorEventSink>) {
    let id = OperationId::from_wire(label);
    let heard = Arc::new(CollectorEventSink::new());
    engine.manager().reserve(
        descriptor(&id, vec![]),
        Arc::clone(&heard) as Arc<dyn OperationEventSink>,
        root_volume_id(),
    );
    (id, heard)
}

fn status(engine: &TestOperations, id: &OperationId) -> Option<LifecycleStatus> {
    engine.manager().lifecycle_status(id)
}

/// It holds no lane while it's checked, waits its turn once it is, and keeps the place its id gave it.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_reserved_start_joins_the_line_at_its_own_place() {
    let engine = TestOperations::new();
    let (running, mut queued) = line(&engine, 0).await;
    let (id, _) = reserve(&engine, "reserved");
    assert_eq!(status(&engine, &id), Some(LifecycleStatus::Running));
    assert!(engine.busy_volume_ids().is_empty());
    queued.push(hold(&engine, "later", vec!["lane"]));

    let mut reserved = hold(&engine, "reserved", vec!["lane"]);

    assert_eq!(engine.manager().preparation_ended(&id), Prepared::HandedOver);
    assert_eq!(status(&engine, &id), Some(LifecycleStatus::Queued));
    let expected = vec![running.id.clone(), id.clone(), queued[0].id.clone()];
    assert_eq!(order_of(engine.manager()), expected);

    let _ = running.release.send(());
    tokio::time::timeout(WAIT, &mut reserved.started)
        .await
        .expect("it's next in line")
        .expect("started");
    assert_eq!(status(&engine, &queued[0].id), Some(LifecycleStatus::Queued));
    finish(&engine, reserved, queued);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_canceled_reservation_says_so_once_and_never_starts() {
    for rollback in [false, true] {
        let engine = TestOperations::new();
        let (id, heard) = reserve(&engine, "reserved");

        engine.cancel_write_operation(&id, rollback);

        assert_eq!(status(&engine, &id), None, "gone at once");
        assert_eq!(heard.cancelled.lock_ignore_poison().len(), 1);
        assert_eq!(heard.settled.lock_ignore_poison().len(), 1);
        // A second press finds nothing to stop.
        engine.cancel_operation(&id);
        assert_eq!(heard.cancelled.lock_ignore_poison().len(), 1);

        let mut late = hold(&engine, "reserved", vec!["lane"]);

        assert_eq!(status(&engine, &id), None);
        assert!(late.started.try_recv().is_err(), "nothing ran");
        assert!(engine.manager().lane_use_snapshot().is_empty());
        assert!(engine.registry().get(&id).is_none());
        assert_eq!(engine.manager().preparation_ended(&id), Prepared::Canceled);
        assert!(!engine.manager().is_reserved(&id), "and nothing is remembered of it");
    }
}

/// Quit stops the ones being checked with the running ones.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_quit_ends_every_reservation() {
    for abort in [false, true] {
        let engine = TestOperations::new();
        let (first, second) = (reserve(&engine, "first"), reserve(&engine, "second"));
        if abort {
            engine.abort_all_write_operations();
        } else {
            engine.cancel_all_write_operations();
        }
        assert!(engine.list_operations().is_empty());
        for (_, heard) in [first, second] {
            assert_eq!(heard.settled.lock_ignore_poison().len(), 1);
        }
    }
}

/// A pause before it started holds: it starts paused, its lane taken, and Resume lets it go.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn one_paused_while_it_was_checked_starts_paused() {
    let engine = TestOperations::new();
    let (id, _) = reserve(&engine, "reserved");
    assert_eq!(engine.pause_operation(&id), PauseOutcome::Applied);

    let state = engine.new_state();
    let (started, _running) = oneshot::channel();
    let (release, held) = oneshot::channel();
    engine.manager().spawn_managed(
        descriptor(&id, vec!["lane"]),
        Arc::clone(&state),
        gated_deferred(id.clone(), started, held),
    );

    assert_eq!(status(&engine, &id), Some(LifecycleStatus::Paused));
    assert!(state.is_stopping_or_paused());
    assert_eq!(engine.resume_operation(&id), PauseOutcome::Applied);
    assert_eq!(status(&engine, &id), Some(LifecycleStatus::Running));
    assert!(!state.is_stopping_or_paused());
    let _ = release.send(());
}

/// Its checks end behind a busy lane right as the person presses Resume: it waits, and starts running.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn one_paused_while_it_was_checked_resumes_while_it_waits() {
    let engine = TestOperations::new();
    let (running, _) = line(&engine, 0).await;
    let (id, _) = reserve(&engine, "reserved");
    assert_eq!(engine.pause_operation(&id), PauseOutcome::Applied);
    let state = engine.new_state();
    let (started, mut starts) = oneshot::channel();
    let (release, held) = oneshot::channel();
    engine.manager().spawn_managed(
        descriptor(&id, vec!["lane"]),
        Arc::clone(&state),
        gated_deferred(id.clone(), started, held),
    );
    assert_eq!(status(&engine, &id), Some(LifecycleStatus::Queued));

    assert_eq!(engine.resume_operation(&id), PauseOutcome::Applied);

    assert!(!state.is_stopping_or_paused());
    let _ = running.release.send(());
    tokio::time::timeout(WAIT, &mut starts)
        .await
        .expect("it's next in line")
        .expect("started");
    assert_eq!(status(&engine, &id), Some(LifecycleStatus::Running));
    let _ = release.send(());
}

/// Whichever Cancel it was, one that lands as the checks end behind a busy lane takes the row off the
/// list: never one that waits for its turn only to stop.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_cancel_as_the_checks_end_never_leaves_a_waiting_row() {
    let engine = TestOperations::new();
    let (running, _) = line(&engine, 0).await;
    for round in 0..2_000 {
        let label = format!("reserved-{round}");
        let (id, heard) = reserve(&engine, &label);
        let together = std::sync::Barrier::new(2);
        std::thread::scope(|threads| {
            threads.spawn(|| {
                together.wait();
                match round % 3 {
                    0 => engine.cancel_write_operation(&id, true),
                    _ => engine.cancel_operation(&id),
                }
            });
            together.wait();
            hold(&engine, &label, vec!["lane"]);
        });
        assert_eq!(status(&engine, &id), None, "round {round}");
        assert!(engine.registry().get(&id).is_none(), "round {round}");
        assert!(heard.settled.lock_ignore_poison().len() <= 1);
        // allowed-discarded-outcome: which of the two won is the race's
        let _ = engine.manager().preparation_ended(&id);
    }
    finish(&engine, running, vec![]);
}

/// A view closes on a waiting operation that left the list, so it has to have seen it wait first.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_dropped_start_is_shown_waiting_before_it_goes() {
    let engine = TestOperations::new();
    let (running, _) = line(&engine, 0).await;
    let (id, _) = reserve(&engine, "reserved");
    hold(&engine, "reserved", vec!["lane"]);
    let before = engine.manager().emit_count();

    engine.cancel_operation(&id);

    assert_eq!(engine.manager().emit_count(), before + 2, "waiting, then gone");
    finish(&engine, running, vec![]);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_reservation_nothing_came_of_is_the_callers_to_free() {
    let engine = TestOperations::new();
    let (id, heard) = reserve(&engine, "reserved");
    assert_eq!(engine.manager().preparation_ended(&id), Prepared::NotStarted);
    assert!(!engine.manager().cancel_if_preparing(&id), "it has its ending already");
    engine.manager().free_reserved(&id);
    assert!(engine.list_operations().is_empty());
    assert!(heard.cancelled.lock_ignore_poison().is_empty());
}
