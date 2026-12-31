//! A rest that's canceled while its checks run never began either (#1975, #261): ❗ it's given back in the moment of the
//! Cancel, by the same rules as one that waits in the queue, and exactly one start ever has it.

use std::sync::atomic::{AtomicBool, Ordering};

use cmdr_operation_log::rollback::VolumeLookup as _;

use super::*;
use crate::host::OperationVolumes;

impl Rig {
    /// Runs `then` once, from inside the checks of the next start: a share they connect arrives.
    fn during_the_next_checks(&self, then: impl FnOnce(&crate::Operations, OperationId) + Send + 'static) {
        let volumes = self.journaled.engine.volumes();
        let id = match self.between {
            Between::Disks => test_volume_id("root"),
            Between::Servers => test_volume_id("dst"),
        };
        // The very same volume, so nobody takes it for a drive that came back.
        let serves = volumes.get(&id).expect("it's there");
        // A root of its own, so no path counts as a share's.
        volumes.play_share(&id, &app_path_buf("/no-such-share"), Ok(serves));
        let (engine, then) = ((*self.journaled.engine).clone(), Mutex::new(Some(then)));
        volumes.on_volume_arrival(Box::new(move |_| {
            let Some(then) = then.lock_ignore_poison().take() else {
                return;
            };
            // ❗ The newest: another job may have the drives.
            let checked = engine.manager().running_ids().pop().expect("it's on the list");
            then(&engine, checked);
        }));
    }
}

impl Waiting {
    /// Asks for the rest of `of`.
    async fn asks_for(&self, by: By, of: &OperationId) -> OperationId {
        match by {
            By::TheButton => match self.engine().retry_failed_operation(of).await {
                Ok(RetryOutcome::Started { operation_id }) => OperationId::from_wire(operation_id),
                other => panic!("❗ {:?}: {other:?}", self.rig.between),
            },
            By::APaste => self.rig.starts_a_paste(Some(of.clone())).await,
        }
    }

    /// Asks for the rest, and cancels it while it's checked. Its id.
    async fn asked_for_and_canceled_in_its_checks(&self, by: By, of: &OperationId, cell: &str) -> OperationId {
        let at_once = Arc::new(AtomicBool::new(false));
        let (says, first) = (Arc::clone(&at_once), of.clone());
        self.rig.during_the_next_checks(move |engine, rest| {
            let offers = |id: &OperationId| engine.kept_operation(id).is_some_and(|row| row.can_retry);
            assert!(!offers(&first), "one job, started once");
            engine.cancel_operation(&rest);
            says.store(offers(&first) && offers(&rest), Ordering::SeqCst);
        });
        let id = self.asks_for(by, of).await;
        assert!(self.engine().manager().lifecycle_status(&id).is_none(), "{cell}");
        assert!(at_once.load(Ordering::SeqCst), "❗ {cell}: there again at once");
        id
    }

    async fn assert_a_paste_finishes_it(&self, of: OperationId, cell: &str) {
        let pasted = self.rig.paste("to", Some(of)).await;
        assert!(pasted.asked.is_empty(), "❗ {cell}: {:?}", pasted.asked);
        self.rig.assert_moved(cell).await;
    }
}

impl Rig {
    async fn assert_moved(&self, cell: &str) {
        for name in ["a.txt", "b.txt", "c.txt"] {
            assert_eq!(self.read(&format!("cut/{name}")).await, None, "❗ {cell}: {name}");
            let landed = self.read(&format!("to/{name}")).await;
            assert_eq!(landed.as_deref(), Some("mine"), "❗ {cell}: {name}");
        }
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_rest_canceled_while_its_checked_leaves_the_button_and_the_next_paste_as_they_were() {
    for between in BOTH {
        for first in [First::Canceled, First::Stopped] {
            for by in [By::TheButton, By::APaste] {
                let cell = format!("{between:?}, {first:?}, {by:?}");
                let waiting = Waiting::after(first, between).await;
                let run = waiting.run.id.clone();
                let had_a_row = waiting.has_a_row(&run);

                // While it's checked, in the queue, and while it's checked again.
                let second = waiting.asked_for_and_canceled_in_its_checks(by, &run, &cell).await;
                let third = waiting.asked_for_and_canceled(by, &run).await;
                let fourth = waiting.asked_for_and_canceled_in_its_checks(by, &run, &cell).await;

                assert!(waiting.offers_the_rest(&run), "❗ {cell}");
                assert_eq!(waiting.has_a_row(&run), had_a_row, "❗ {cell}");
                for rest in [&second, &third, &fourth] {
                    assert!(
                        waiting.offers_the_rest(rest),
                        "❗ {cell}: its own dialog asks by its own id"
                    );
                    assert!(!waiting.has_a_row(rest), "{cell}");
                }
                waiting.lets_go().await;
                waiting.assert_a_paste_finishes_it(fourth, &cell).await;
                assert!(!waiting.offers_the_rest(&run), "❗ {cell}: it's done");
            }
        }
    }
}

/// However often: only the last few jobs are remembered, and the one it's about must not be the one that goes.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn no_number_of_cancels_forgets_the_job() {
    let waiting = Waiting::after(First::Canceled, Between::Servers).await;
    let run = waiting.run.id.clone();
    for round in 0..2 * REMEMBERED {
        let cell = format!("round {round}");
        waiting
            .asked_for_and_canceled_in_its_checks(By::TheButton, &run, &cell)
            .await;
    }
    waiting.lets_go().await;
    waiting.assert_a_paste_finishes_it(run, "after them").await;
}

/// "No files were copied" would hide the ones that the first run brought.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_rest_canceled_while_its_checked_says_that_files_are_there() {
    for between in BOTH {
        for is_move in [true, false] {
            let cell = format!("{between:?}, move: {is_move}");
            let journaled = Journaled::with(|engine| {
                let engine = engine.carrying_on_past_failures();
                match between {
                    Between::Disks => engine.items_on_another_disk(|_| true),
                    Between::Servers => engine,
                }
            });
            let mut rig = Rig::on(journaled, between).await;
            rig.is_move = is_move;
            let run = rig.paste_with("to", None, OnAsk::Cancels).await;
            rig.during_the_next_checks(|engine, rest| engine.cancel_operation(&rest));

            let pressed = rig.journaled.engine.retry_failed_operation(&run.id).await;

            assert!(
                matches!(pressed, Ok(RetryOutcome::Started { .. })),
                "{cell}: {pressed:?}"
            );
            let canceled = run.events.cancelled.lock_ignore_poison().clone();
            assert_eq!(canceled.len(), 2, "{cell}");
            let said = &canceled[1].rollback;
            assert!(said.goes_on, "❗ {cell}: {said:?}");
            let in_both = said.originals_still_in_place;
            assert_eq!(in_both.is_some(), is_move, "❗ {cell}: {said:?}");
            assert!(
                in_both.is_none_or(|said| said.files.is_none()),
                "{cell}: nobody counted"
            );
        }
    }
}

/// The clipboard keeps the name of the paste that was canceled in the queue, however many are canceled in their checks
/// after it, and only the last few names are kept. ❗ The one it goes by is never the one that's forgotten.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_name_the_clipboard_goes_by_isnt_forgotten() {
    for between in BOTH {
        let cell = format!("{between:?}");
        let waiting = Waiting::after(First::Canceled, between).await;
        let queued = waiting.asked_for_and_canceled(By::APaste, &waiting.run.id).await;
        for _ in 0..12 {
            waiting
                .asked_for_and_canceled_in_its_checks(By::APaste, &queued, &cell)
                .await;
        }
        waiting.lets_go().await;
        waiting.assert_a_paste_finishes_it(queued, &cell).await;
    }
}

/// The start whose checks still run has no say in the rest any more once it was canceled: a press in between has it.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_press_right_after_the_cancel_keeps_the_rest() {
    for between in BOTH {
        for by in [By::TheButton, By::APaste] {
            let cell = format!("{between:?}, {by:?}");
            let waiting = Waiting::after(First::Canceled, between).await;
            let run = waiting.run.id.clone();
            let pressed = Arc::new(Mutex::new(None));
            let (says, first) = (Arc::clone(&pressed), run.clone());
            waiting.rig.during_the_next_checks(move |engine, rest| {
                engine.cancel_operation(&rest);
                let press = engine.retry_failed_operation(&first);
                let press = tokio::task::block_in_place(|| tokio::runtime::Handle::current().block_on(press));
                *says.lock_ignore_poison() = Some(press);
            });

            waiting.asks_for(by, &run).await;

            let press = pressed.lock_ignore_poison().take().expect("it was pressed");
            let Ok(RetryOutcome::Started { operation_id }) = press else {
                panic!("❗ {cell}: {press:?}");
            };
            let has_it = OperationId::from_wire(operation_id);
            let status = waiting.engine().manager().lifecycle_status(&has_it);
            assert_eq!(status, Some(LifecycleStatus::Queued), "{cell}");
            assert!(!waiting.offers_the_rest(&run), "❗ {cell}: one job, started once");
            let again = waiting.engine().retry_failed_operation(&run).await;
            assert!(
                matches!(again, Ok(RetryOutcome::NothingToRetry)),
                "❗ {cell}: {again:?}"
            );
            waiting.lets_go().await;
            waiting.rig.assert_moved(&cell).await;
        }
    }
}

/// ❗ Wherever between the first row and the start's answer the Cancel lands, the rest is there again after it.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_cancel_as_the_checks_end_always_gives_the_rest_back() {
    for by in [By::TheButton, By::APaste] {
        let waiting = Waiting::after(First::Stopped, Between::Servers).await;
        let run = waiting.run.id.clone();
        for round in 0..300_u32 {
            let engine = waiting.engine().clone();
            let busy = waiting.busy.clone();
            let cancels = tokio::task::spawn_blocking(move || {
                let live = || engine.live_operation_ids().into_iter().find(|id| *id != busy);
                let rest = loop {
                    if let Some(rest) = live() {
                        break rest;
                    }
                    std::hint::spin_loop();
                };
                for _ in 0..(round % 30) * 200 {
                    std::hint::spin_loop();
                }
                engine.cancel_operation(&rest);
                rest
            });
            let started = waiting.asks_for(by, &run).await;
            let canceled = cancels.await.expect("it cancels");
            assert_eq!(started, canceled);
            let is_there = (waiting.offers_the_rest(&run), waiting.has_a_row(&run));
            assert_eq!(is_there, (true, true), "❗ {by:?}, round {round}");
        }
        waiting.lets_go().await;
        waiting.assert_a_paste_finishes_it(run, &format!("{by:?}")).await;
    }
}

/// A caller that goes away in the middle of the checks started nothing. ❗ The queue hears that the row
/// has its Retry again: it heard the list without one while the checks ran.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_start_that_fell_over_gives_the_rest_back() {
    for between in BOTH {
        for by in [By::TheButton, By::APaste] {
            let cell = format!("{between:?}, {by:?}");
            let waiting = Waiting::after(First::Stopped, between).await;
            let run = waiting.run.id.clone();
            waiting.rig.during_the_next_checks(|_, _| panic!("on purpose"));
            let start = futures_util::FutureExt::catch_unwind(std::panic::AssertUnwindSafe(waiting.asks_for(by, &run)));

            assert!(start.await.is_err(), "{cell}");

            assert!(waiting.offers_the_rest(&run), "❗ {cell}");
            let heard = waiting
                .rig
                .journaled
                .engine
                .events()
                .operations_changed
                .lock_ignore_poison()
                .last()
                .cloned();
            let row = heard.and_then(|list| list.operations.into_iter().find(|row| row.operation_id == run.as_str()));
            assert!(row.is_some_and(|row| row.can_retry), "❗ {cell}");
            waiting.lets_go().await;
            waiting.assert_a_paste_finishes_it(run, &cell).await;
        }
    }
}
