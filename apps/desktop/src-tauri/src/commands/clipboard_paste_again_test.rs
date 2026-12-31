//! ⌘X, ⌘V to a server, Cancel, ⌘V (#2681), through the command bodies: what the first paste brought isn't
//! asked about, and every file ends up in one place. Which files the engine then trusts is its own to test
//! (`crates/cmdr-operations/src/manager/retry/stopped_moves_tests.rs`); here it's which pastes are the same job.
//!
//! The app's own terminal effects run where its sink runs them, over the clipboards in memory of the parent.

use super::*;
use crate::host_wiring::operations::terminal_effects::{self, AppTerminalEffects};
use crate::volume_registry::get_volume_manager;
use cmdr_fs::app_path::AppPathBuf;
use cmdr_fs::volume::{InMemoryVolume, Volume};
use cmdr_operations::testing::{CancelRollback, FaultyVolume, HeardEvent, OriginalsStillInPlace, WithEffects};
use cmdr_operations::{WriteCancelledEvent, WriteOperationType};

/// `a.txt`, `b.txt`, and `c.txt` cut on this computer, and a server that has another `b.txt` in both of its
/// folders, so a paste stops there with `a` in both places.
struct Rig {
    _dir: AppTestDir,
    cut: Vec<PathBuf>,
    board: Pasteboard,
    server: Arc<InMemoryVolume>,
    id: VolumeId,
    /// Presses ⌘X again right before the stop reaches the clipboard.
    cuts_again_at_the_stop: bool,
}

/// The paths a paste asked about, and whether it went through.
type Ended = (Vec<String>, bool);

impl Rig {
    async fn new(name: &str) -> Self {
        let dir = AppTestDir::new(name);
        let (cut, _to) = files(&dir, &["a.txt", "b.txt", "c.txt"]);
        let server = Arc::new(InMemoryVolume::new("photos").with_space_info(10_000_000, 10_000_000));
        for folder in ["/inbox", "/other"] {
            server.create_directory(&at(folder)).await.expect("a folder");
        }
        let id = cmdr_fs::testing::test_volume_id(name);
        get_volume_manager().force_register(&id, one_by_one(&server));
        let rig = Self {
            _dir: dir,
            cut,
            board: Pasteboard::default(),
            server,
            id,
            cuts_again_at_the_stop: false,
        };
        rig.theirs("/inbox/b.txt").await;
        rig.board.cut(&rig.cut);
        rig
    }

    async fn theirs(&self, path: &str) {
        self.server.create_file(&at(path), b"theirs").await.expect("a clash");
    }

    async fn stands(&self, path: &str) -> bool {
        self.server.exists(&at(path)).await
    }

    /// ⌘V into `folder`, canceled at its first question, and the clipboard's part done.
    async fn paste(&self, folder: &str) -> Ended {
        let read = self.board.paste_read().await;
        assert!(read.is_cut, "it moves");
        self.start(&read, folder, true).await
    }

    async fn start(&self, read: &ClipboardReadResult, folder: &str, pastes_cut: bool) -> Ended {
        let ends_before = self.board.ends.load(Ordering::SeqCst);
        let events = Arc::new(CollectorEventSink::new());
        let id = self.starts(read, &events, folder, pastes_cut).await;
        let is_over = || !events.settled.lock_ignore_poison().is_empty();
        wait_until_async(SETTLE_BUDGET, "the paste asks or ends", || {
            is_over() || !events.conflicts.lock_ignore_poison().is_empty()
        })
        .await;
        if !is_over() {
            app_engine().cancel_write_operation(&id, false);
            wait_until_async(SETTLE_BUDGET, "the paste settles", is_over).await;
        }
        wait_until_async(SETTLE_BUDGET, "the cut's end reaches the clipboard", || {
            self.board.ends.load(Ordering::SeqCst) > ends_before
        })
        .await;
        let conflicts = events.conflicts.lock_ignore_poison();
        let asked = conflicts.iter().map(|clash| clash.destination_path.clone()).collect();
        (asked, !events.complete.lock_ignore_poison().is_empty())
    }

    /// Another move that waits for an answer, so whatever starts next is queued. Its id, and what it told.
    async fn has_the_drives(&self) -> (OperationId, Arc<CollectorEventSink>) {
        let other = self.cut[0].with_file_name("busy.txt");
        std::fs::write(&other, b"mine").expect("a file");
        self.theirs("/other/busy.txt").await;
        let read = ClipboardReadResult {
            paths: vec![crate::test_support::native_app_path(&other).wire().into_owned()],
            ..self.board.paste_read().await
        };
        let events = Arc::new(CollectorEventSink::new());
        let id = self.starts(&read, &events, "/other", false).await;
        wait_until_async(SETTLE_BUDGET, "it asks", || {
            !events.conflicts.lock_ignore_poison().is_empty()
        })
        .await;
        (id, events)
    }

    async fn starts(
        &self,
        read: &ClipboardReadResult,
        events: &Arc<CollectorEventSink>,
        folder: &str,
        pastes_cut: bool,
    ) -> OperationId {
        let started = move_between_volumes_on(
            Ok(app_engine()),
            self.hears(events),
            cmdr_fs::volume::root_volume_id_ref().clone(),
            read.paths.clone(),
            self.id.clone(),
            folder.to_string(),
            Some(VolumeCopyConfig {
                conflict_resolution: ConflictResolution::Stop,
                pastes_cut,
                ..VolumeCopyConfig::default()
            }),
            Initiator::User,
        )
        .await
        .expect("the paste starts");
        OperationId::from_wire(started.operation_id.as_str())
    }

    fn hears(&self, events: &Arc<CollectorEventSink>) -> Arc<dyn OperationEventSink> {
        let (board, cut) = (self.board.clone(), self.cut.clone());
        let cuts_again = self.cuts_again_at_the_stop;
        Arc::new(WithEffects {
            inner: Arc::clone(events),
            effects: Box::new(move |event| {
                if cuts_again && matches!(event, HeardEvent::Cancelled(_)) {
                    board.cut(&cut);
                }
                apps_effects(event);
            }),
        })
    }

    /// The first ⌘V, canceled at the question about `b`, which then goes out of the way.
    async fn canceled(&self) {
        let (asked, _) = self.paste("/inbox").await;
        assert!(asked[0].ends_with("b.txt"), "{asked:?}");
        assert!(
            self.cut[0].exists() && self.stands("/inbox/a.txt").await,
            "a is in both"
        );
        self.server.delete(&at("/inbox/b.txt")).await.expect("it goes");
    }

    fn assert_asked_about_a(&self, (asked, _): &Ended) {
        assert!(asked.len() == 1 && asked[0].ends_with("a.txt"), "❗ {asked:?}");
        assert!(self.cut[0].exists(), "❗ the original stays");
    }
}

/// `events`, with what the app's own sink does at each event before anybody hears of it.
pub(in crate::commands::clipboard) fn with_the_apps_effects(
    events: &Arc<CollectorEventSink>,
) -> Arc<dyn OperationEventSink> {
    Arc::new(WithEffects {
        inner: Arc::clone(events),
        effects: Box::new(apps_effects),
    })
}

fn apps_effects(event: HeardEvent) {
    let fx = AppTerminalEffects {
        operations: Some(app_engine()),
    };
    match event {
        HeardEvent::SourceItemDone(event) => terminal_effects::source_done(&event),
        HeardEvent::Complete(event) => terminal_effects::complete(&fx, *event, |_| ()),
        HeardEvent::Cancelled(event) => terminal_effects::cancelled(&fx, event, |_| ()),
        HeardEvent::Error(event) => terminal_effects::error(&fx, event, |_| ()),
    }
}

/// `server`, taking one file at a time, so the first is there before the next one asks.
pub(in crate::commands::clipboard) fn one_by_one(server: &Arc<InMemoryVolume>) -> Arc<dyn Volume> {
    FaultyVolume::wrapping(Arc::clone(server))
        .with_max_concurrent_ops(1)
        .arc()
}

/// What the engine tells the app's sink when the paste `id`, a rest, is canceled during its checks.
pub(in crate::commands::clipboard) fn cancels_a_rest_in_its_checks(id: &OperationId) {
    apps_effects(HeardEvent::Cancelled(WriteCancelledEvent {
        operation_id: id.to_string(),
        operation_type: WriteOperationType::Move,
        files_processed: 0,
        rollback: CancelRollback {
            goes_on: true,
            originals_still_in_place: Some(OriginalsStillInPlace { count: 3, files: None }),
            ..CancelRollback::none()
        },
        not_transferred: None,
    }));
}

/// The paste `id` is canceled in the queue: nothing else tells the app its end.
pub(in crate::commands::clipboard) fn cancels_in_the_queue(id: &OperationId) {
    crate::host_wiring::operations::events::TauriEngineEvents::new(None).queued_operation_canceled(id);
}

fn at(path: &str) -> AppPathBuf {
    AppPathBuf::parse(path, cmdr_fs::app_path::PathFlavor::Posix).expect("an app path")
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn pasting_a_cut_again_after_a_cancel_asks_nothing_and_finishes_it() {
    let _turn = TURN.lock().await;
    let rig = Rig::new("paste_again").await;
    rig.canceled().await;

    let (asked, went_through) = rig.paste("/inbox").await;

    assert!(asked.is_empty() && went_through, "❗ {asked:?}");
    for (original, name) in rig.cut.iter().zip(["a.txt", "b.txt", "c.txt"]) {
        assert!(!original.exists(), "❗ {name} is in one place");
        assert!(rig.stands(&format!("/inbox/{name}")).await, "❗ {name}");
    }
    assert!(rig.board.held().is_empty(), "the cut is used up");
}

/// A cut folder never leaves whole before the end, so nothing of the cut is off the clipboard. ❗ The person is told
/// all the same that pasting again takes the rest, and only once some of it is at the destination.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_cut_folder_that_arrived_in_part_is_spoken_of_as_a_rest() {
    let _turn = TURN.lock().await;
    for some_arrive in [true, false] {
        let mut rig = Rig::new(&format!("paste_again_folder_{some_arrive}")).await;
        let from = rig.cut[0].parent().expect("a folder").to_path_buf();
        // In the order the move takes them: what comes first is there when the next one asks.
        let mut names = vec!["1-album", "2-album"];
        if !some_arrive {
            names.remove(0);
        }
        rig.cut = names.iter().map(|name| from.join(name)).collect();
        for folder in &rig.cut {
            std::fs::create_dir(folder).expect("a cut folder");
            std::fs::write(folder.join("b.txt"), b"mine").expect("a file");
        }
        rig.server
            .create_directory(&at("/inbox/2-album"))
            .await
            .expect("a folder");
        rig.theirs("/inbox/2-album/b.txt").await;
        rig.board.cut(&rig.cut);

        let (asked, _) = rig.paste("/inbox").await;

        assert!(asked[0].ends_with("2-album/b.txt"), "{asked:?}");
        assert_eq!(rig.stands("/inbox/1-album/b.txt").await, some_arrive);
        assert_eq!(rig.board.held(), rig.cut, "all of it stays cut");
        let told = rig.board.told.lock_ignore_poison().len();
        assert_eq!(told, usize::from(some_arrive), "❗ some arrived: {some_arrive}");
    }
}

/// What it brought is known through two stops.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_second_cancel_forgets_nothing() {
    let _turn = TURN.lock().await;
    let rig = Rig::new("paste_again_twice").await;
    rig.canceled().await;
    rig.theirs("/inbox/c.txt").await;
    let (asked, _) = rig.paste("/inbox").await;
    assert!(asked.len() == 1 && asked[0].ends_with("c.txt"), "{asked:?}");
    rig.server.delete(&at("/inbox/c.txt")).await.expect("it goes");

    let (asked, went_through) = rig.paste("/inbox").await;

    assert!(asked.is_empty() && went_through, "❗ {asked:?}");
    assert!(rig.cut.iter().all(|original| !original.exists()));
}

/// ⌘V, canceled during its checks, and ⌘V again: what the first one brought is still known.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_paste_that_never_ran_forgets_nothing() {
    let _turn = TURN.lock().await;
    let rig = Rig::new("paste_again_never_ran").await;
    rig.canceled().await;
    let read = rig.board.paste_read().await;
    let sources = crate::commands::wire_path::start_paths(read.paths.iter().map(String::as_str)).expect("paths");
    let never_ran = OperationId::from_wire("op-paste-again-never-ran");
    drop(clipboard::cut_paste::HeldCut::take(&never_ran, &sources, sources.len()).expect("its cut"));

    let (asked, went_through) = rig.paste("/inbox").await;

    assert!(asked.is_empty() && went_through, "❗ {asked:?}");
}

/// The rest, canceled in its checks, then in the queue before and after the start says that the checks ended, and
/// pasted again. ❗ Each time the whole cut waits for the next ⌘V at once, whatever the checks still do.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_rest_canceled_before_it_runs_leaves_the_cut_as_it_was() {
    let _turn = TURN.lock().await;
    let rig = Rig::new("paste_again_before_it_runs").await;
    rig.canceled().await;
    let (held, writes) = (rig.board.held(), rig.board.writes());
    let ends = || rig.board.ends.load(Ordering::SeqCst);
    let ends_before = ends();
    let mut goes_on_from = Vec::new();
    for (name, settles) in [("checks", 0), ("queue-early", 0), ("queue", 1), ("checks-again", 0)] {
        let id = OperationId::from_wire(format!("op-before-it-runs-{name}"));
        let ended = ends();
        let read = rig.board.paste_read().await;
        assert!(read.is_cut, "❗ {name}: the cut is whole");
        let sources = crate::commands::wire_path::start_paths(read.paths.iter().map(String::as_str)).expect("paths");
        let cut = clipboard::cut_paste::HeldCut::take(&id, &sources, sources.len()).expect("its cut");
        goes_on_from.push(cut.is_of(&sources).expect("exactly its files").expect("it's a rest"));
        assert!(!rig.board.paste_read().await.is_cut, "{name}: the paste has it");
        match name {
            "queue" => {
                assert!(cut.keep());
                cancels_in_the_queue(&id);
                wait_until_async(SETTLE_BUDGET, "the cut's end reaches the clipboard", || ends() > ended).await;
            }
            "queue-early" => {
                cancels_in_the_queue(&id);
                assert!(rig.board.paste_read().await.is_cut, "❗ {name}: at once");
                assert!(cut.keep(), "❗ {name}: its end is dealt with");
                assert!(rig.board.paste_read().await.is_cut, "❗ {name}: the next paste's still");
            }
            _ => {
                cancels_a_rest_in_its_checks(&id);
                assert!(rig.board.paste_read().await.is_cut, "❗ {name}: at once");
                drop(cut);
            }
        }
        assert_eq!(ends() - ended, settles, "❗ {name}: one ending");
        assert_eq!(rig.board.held(), held, "{name}");
    }
    assert_eq!(ends() - ends_before, 1);
    assert_eq!(rig.board.writes(), writes + 1, "only the one that ran its end wrote");
    // The engine knows a queued one by its own name (`StoppedMoves::stands_for`).
    assert_eq!(goes_on_from[0], goes_on_from[1]);
    assert_eq!(goes_on_from[1], goes_on_from[2]);
    assert_eq!(goes_on_from[3].as_str(), "op-before-it-runs-queue");
}

/// ❗ Whenever the Cancel lands, during the checks, as they end, or in the queue: the next ⌘V has the whole cut, asks
/// about nothing that arrived, and finishes it.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_rest_canceled_at_any_moment_before_it_runs_is_pasted_again() {
    let _turn = TURN.lock().await;
    let rig = Rig::new("paste_again_any_moment").await;
    rig.canceled().await;
    let held = rig.board.held();
    let (busy, busy_ended) = rig.has_the_drives().await;
    for round in 0..150_u32 {
        let read = rig.board.paste_read().await;
        assert!(read.is_cut, "❗ round {round}");
        let events = Arc::new(CollectorEventSink::new());
        let id = rig.starts(&read, &events, "/inbox", true).await;
        for _ in 0..(round % 30) * 2_000 {
            std::hint::spin_loop();
        }
        app_engine().cancel_write_operation(&id, false);
        wait_until_async(SETTLE_BUDGET, "the cut is whole again", || {
            clipboard::get_cut_state().is_some()
        })
        .await;
        assert!(events.cancelled.lock_ignore_poison().len() <= 1, "❗ round {round}");
        assert_eq!(rig.board.held(), held, "❗ round {round}");
    }
    app_engine().cancel_write_operation(&busy, false);
    wait_until_async(SETTLE_BUDGET, "the drives are free", || {
        !busy_ended.settled.lock_ignore_poison().is_empty()
    })
    .await;

    let (asked, went_through) = rig.paste("/inbox").await;

    assert!(asked.is_empty() && went_through, "❗ {asked:?}");
    for (original, name) in rig.cut.iter().zip(["a.txt", "b.txt", "c.txt"]) {
        assert!(
            !original.exists() && rig.stands(&format!("/inbox/{name}")).await,
            "❗ {name}"
        );
    }
    assert!(rig.board.held().is_empty(), "the cut is used up");
}

/// The issue's second box.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_file_somebody_changed_on_the_server_since_is_asked_about() {
    let _turn = TURN.lock().await;
    let rig = Rig::new("paste_again_changed").await;
    rig.canceled().await;
    rig.server
        .replace_file_from_outside(&at("/inbox/a.txt"), b"edited".to_vec(), 1_735_689_600);

    let ended = rig.paste("/inbox").await;

    rig.assert_asked_about_a(&ended);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_new_cut_of_the_same_files_is_a_new_job() {
    let _turn = TURN.lock().await;
    let rig = Rig::new("paste_again_new_cut").await;
    rig.canceled().await;
    rig.board.cut(&rig.cut);

    let ended = rig.paste("/inbox").await;

    rig.assert_asked_about_a(&ended);
}

/// A new cut while the first paste still runs: what that one brought says nothing about this one.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_cut_made_while_the_paste_ran_starts_with_nothing() {
    let _turn = TURN.lock().await;
    let mut rig = Rig::new("paste_again_newer").await;
    rig.cuts_again_at_the_stop = true;
    rig.canceled().await;

    let ended = rig.paste("/inbox").await;

    rig.assert_asked_about_a(&ended);
}

/// Nobody vouches for what the second one left, so ❗ the first one's record is no use to a third.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_paste_that_stopped_without_a_record_leaves_none() {
    let _turn = TURN.lock().await;
    let rig = Rig::new("paste_again_no_record").await;
    rig.canceled().await;
    let read = rig.board.paste_read().await;
    let sources: Vec<AppPathBuf> = read
        .paths
        .iter()
        .map(|path| AppPathBuf::from_wire(path).expect("an app path"))
        .collect();
    let ends = rig.board.ends.load(Ordering::SeqCst);
    let second = OperationId::from_wire("op-paste-again-pulled");
    let held = clipboard::cut_paste::HeldCut::take(&second, &sources, sources.len()).expect("its cut");
    assert!(held.is_of(&sources).flatten().is_some());
    assert!(held.keep());
    clipboard::cut_paste::settle_for_operation(&second, MoveEnding::LeftSome);
    wait_until_async(SETTLE_BUDGET, "its end reaches the clipboard", || {
        rig.board.ends.load(Ordering::SeqCst) > ends
    })
    .await;

    let ended = rig.paste("/inbox").await;

    rig.assert_asked_about_a(&ended);
}

/// The rest goes to another folder, and then what that one left is its own.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_paste_into_another_folder_knows_nothing_of_the_first() {
    let _turn = TURN.lock().await;
    let rig = Rig::new("paste_again_other").await;
    rig.canceled().await;
    rig.theirs("/other/a.txt").await;

    let ended = rig.paste("/other").await;
    rig.assert_asked_about_a(&ended);

    // ❗ Back in the first folder, a paste since then has made it somebody's guess.
    let ended = rig.paste("/inbox").await;
    rig.assert_asked_about_a(&ended);
}

/// F6 on the same files into the same folder goes through the same command, and is no paste.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_move_that_is_no_paste_asks_as_ever() {
    let _turn = TURN.lock().await;
    let rig = Rig::new("paste_again_f6").await;
    rig.canceled().await;
    let read = rig.board.paste_read().await;

    let ended = rig.start(&read, "/inbox", false).await;

    rig.assert_asked_about_a(&ended);
}

/// Cmdr restarted, and an entry of its last run would ask first anyway. A cut of local files that is still
/// marked on Windows' clipboard moves, and asks.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn after_a_restart_it_asks_as_ever() {
    let _turn = TURN.lock().await;
    let rig = Rig::new("paste_again_restart").await;
    rig.canceled().await;
    clipboard::forget_as_a_restart_does();
    let (paths, ends) = (rig.board.held(), Arc::clone(&rig.board.ends));
    let read = read_for_paste(
        move || {
            Ok(ClipboardFiles {
                paths,
                marked_cut: true,
                write_count: None,
            })
        },
        move |_, _, _| {
            ends.fetch_add(1, Ordering::SeqCst);
        },
        Box::new(|_| {}),
    )
    .await
    .expect("a read");
    assert!(read.is_cut);

    let ended = rig.start(&read, "/inbox", true).await;

    rig.assert_asked_about_a(&ended);
}
