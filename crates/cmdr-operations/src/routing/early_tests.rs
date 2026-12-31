//! A copy's and a move's id before their checks (`early.rs`): the id comes first, ❗ every refusal
//! still refuses through both doors with nothing touched, and a Cancel meanwhile leaves no trace.
//!
//! The checks are held back by the read itself, which waits for the test, so no cell waits on a clock.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::mpsc;
use std::time::Duration;

use cmdr_fs::ignore_poison::IgnorePoison;
use cmdr_fs::testing::{TestDir, test_volume_id, wait_until_async};
use cmdr_fs::volume::{InMemoryVolume, RoutedKind, Volume, root_volume_id};
use cmdr_operation_log::store::{open_read_connection, recent_operations};
use cmdr_operation_log::types::{Initiator, OperationId};

use super::{EarlyTransfer, PreparedAs};
use crate::event_sinks::{CollectorEventSink, OperationEventSink};
use crate::testing::{TestOperationLog, TestOperations, app_path_of, app_paths_of};
use crate::types::{
    LifecycleStatus, ReadOnlySide, VolumeCopyConfig, WriteOperationError, WriteOperationPhase,
    WriteOperationStartResult, WriteOperationType,
};

const WAIT: Duration = Duration::from_secs(10);

/// `from/{a.txt, b.txt, album/inside/c.txt}` and an empty `to/`, on an engine with a journal and a
/// home folder of its own, `people/me`.
struct Rig {
    log: TestOperationLog,
    engine: TestOperations,
    heard: Arc<CollectorEventSink>,
    dir: TestDir,
}

/// What a start names.
struct Asked {
    is_move: bool,
    from: &'static str,
    sources: Vec<PathBuf>,
    to: &'static str,
    dest: String,
    config: VolumeCopyConfig,
}

/// An early start whose checks wait for [`Self::let_go`].
struct HeldBack {
    started: Result<WriteOperationStartResult, WriteOperationError>,
    gate: mpsc::Sender<()>,
    prepared: tokio::sync::oneshot::Receiver<PreparedAs>,
}

impl HeldBack {
    fn id(&self) -> OperationId {
        let started = self.started.as_ref().expect("it has its id");
        OperationId::from_wire(started.operation_id.as_str())
    }

    async fn let_go(self) -> PreparedAs {
        self.gate.send(()).expect("the read waits");
        let prepared = tokio::time::timeout(WAIT, self.prepared).await;
        prepared.expect("the checks end").expect("they say how")
    }
}

impl Rig {
    fn new() -> Self {
        let dir = TestDir::new("early_id");
        for folder in ["from/album/inside", "to", "people/me"] {
            std::fs::create_dir_all(dir.join(folder)).expect("seed");
        }
        for file in [
            "from/a.txt",
            "from/b.txt",
            "from/album/inside/c.txt",
            "people/me/own.txt",
        ] {
            std::fs::write(dir.join(file), file).expect("seed");
        }
        let log = TestOperationLog::opened("early-id");
        let home = dir.join("people/me");
        let engine = TestOperations::with(|builder| builder.operation_log(log.log().clone()).home_folder(home));
        engine.register_local_root();
        let heard = Arc::new(CollectorEventSink::new());
        Self {
            log,
            engine,
            heard,
            dir,
        }
    }

    fn asked(&self, is_move: bool, sources: &[&str], dest: &str) -> Asked {
        Asked {
            is_move,
            from: "root",
            sources: sources.iter().map(|source| self.dir.join(source)).collect(),
            to: "root",
            dest: app_path_of(&self.dir.join(dest)).wire().into_owned(),
            config: VolumeCopyConfig {
                progress_interval_ms: 0,
                ..VolumeCopyConfig::default()
            },
        }
    }

    /// The window's door, its checks held back.
    async fn begin(&self, asked: Asked) -> HeldBack {
        let (gate, waits) = mpsc::channel();
        let (says, prepared) = tokio::sync::oneshot::channel();
        let sources = app_paths_of(&asked.sources);
        let transfer = EarlyTransfer {
            events: Arc::clone(&self.heard) as Arc<dyn OperationEventSink>,
            source_volume_id: test_volume_id(asked.from),
            item_count: sources.len(),
            first_sources: sources.iter().take(1).cloned().collect(),
            dest_volume_id: test_volume_id(asked.to),
            dest_path: asked.dest,
            config: asked.config,
            initiator: Initiator::User,
            with_id: Box::new(move |_| {
                Box::new(move |config| {
                    let _ = waits.recv();
                    let says = Box::new(move |_: &OperationId, prepared| {
                        let _ = says.send(prepared);
                    });
                    Ok((sources, config, says))
                })
            }),
        };
        let started = match asked.is_move {
            true => transfer.begin_move(&self.engine).await,
            false => transfer.begin_copy(&self.engine).await,
        };
        HeldBack {
            started,
            gate,
            prepared,
        }
    }

    /// Everyone else's door.
    async fn start(&self, asked: Asked) -> Result<WriteOperationStartResult, WriteOperationError> {
        let sink = Arc::clone(&self.heard) as Arc<dyn OperationEventSink>;
        let (from, to) = (test_volume_id(asked.from), test_volume_id(asked.to));
        let sources = app_paths_of(&asked.sources);
        let (dest, config, by) = (asked.dest, asked.config, Initiator::Agent);
        match asked.is_move {
            true => {
                let started = self
                    .engine
                    .start_volume_move(sink, from, sources, to, dest, config, by, None);
                started.await
            }
            false => {
                let started = self
                    .engine
                    .start_volume_copy(sink, from, sources, to, dest, config, by, None);
                started.await
            }
        }
    }

    async fn settled(&self) {
        wait_until_async(WAIT, "the operation to settle", || {
            !self.heard.settled.lock_ignore_poison().is_empty()
        })
        .await;
    }

    /// Every path below the rig's folder, so an untouched one compares equal.
    fn everything(&self) -> Vec<PathBuf> {
        fn walk(folder: &Path, into: &mut Vec<PathBuf>) {
            for entry in std::fs::read_dir(folder).expect("reads") {
                let path = entry.expect("reads").path();
                into.push(path.clone());
                if path.is_dir() && !path.is_symlink() {
                    walk(&path, into);
                }
            }
        }
        let mut all = Vec::new();
        walk(&self.dir, &mut all);
        all.sort();
        all
    }

    fn journaled(&self) -> usize {
        self.log.writer().flush_blocking().expect("the journal drains");
        let conn = open_read_connection(self.log.db()).expect("the log reads");
        recent_operations(&conn, 10).expect("the log reads").len()
    }

    /// `asked` is refused as `is_it` says through both doors, with nothing touched, journaled, or left
    /// on the list. `before_the_id`: the window's door says so on the spot, else its operation ends so.
    async fn refuses(
        what: &str,
        before_the_id: bool,
        make: impl Fn(&Self) -> Asked,
        is_it: impl Fn(&WriteOperationError) -> bool,
    ) {
        let rig = Self::new();
        let asked = make(&rig);
        let before = rig.everything();
        let refused = rig.start(asked).await.expect_err(what);
        assert!(is_it(&refused), "{what}, typed to its caller: {refused:?}");
        assert!(rig.heard.errors.lock_ignore_poison().is_empty(), "{what}: said once");
        assert!(rig.heard.settled.lock_ignore_poison().is_empty(), "{what}: said once");
        rig.assert_no_trace(what, &before);

        let rig = Self::new();
        let asked = make(&rig);
        let before = rig.everything();
        let held = rig.begin(asked).await;
        if before_the_id {
            let refused = held.started.expect_err(what);
            assert!(is_it(&refused), "{what}, before the id: {refused:?}");
            assert!(rig.heard.progress.lock_ignore_poison().is_empty(), "{what}");
        } else {
            let id = held.id();
            assert_eq!(held.let_go().await, PreparedAs::Refused, "{what}");
            rig.settled().await;
            let errors = rig.heard.errors.lock_ignore_poison();
            assert_eq!(errors.len(), 1, "{what}: one write-error");
            assert_eq!(errors[0].operation_id, id.as_str(), "{what}");
            assert!(is_it(&errors[0].error), "{what}, as its ending: {:?}", errors[0].error);
        }
        rig.assert_no_trace(what, &before);
    }

    fn assert_no_trace(&self, what: &str, before: &[PathBuf]) {
        assert_eq!(self.everything(), before, "{what}: nothing was touched");
        assert_eq!(self.journaled(), 0, "{what}: the history doesn't know it");
        assert!(
            self.engine.list_operations().is_empty(),
            "{what}: nothing is left on the list"
        );
        assert!(self.engine.busy_volume_ids().is_empty(), "{what}");
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_id_comes_before_the_checks_and_stays_the_operations() {
    for is_move in [false, true] {
        let rig = Rig::new();
        let held = rig.begin(rig.asked(is_move, &["from/a.txt", "from/b.txt"], "to")).await;
        let id = held.id();

        let rows = rig.engine.list_operations();
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].operation_id, id.as_str());
        assert_eq!(rows[0].status, LifecycleStatus::Running);
        assert_eq!(rows[0].items.as_ref().map(|items| items.count), Some(2));
        {
            let progress = rig.heard.progress.lock_ignore_poison();
            assert_eq!(progress.len(), 1, "the dialog has something to show already");
            assert_eq!(progress[0].operation_id, id.as_str());
            assert_eq!(progress[0].phase, WriteOperationPhase::Preparing);
            assert_eq!((progress[0].files_done, progress[0].files_total), (0, 2));
        }
        assert!(rig.dir.join("from/a.txt").exists() && !rig.dir.join("to/a.txt").exists());
        assert_eq!(rig.journaled(), 0);

        assert_eq!(held.let_go().await, PreparedAs::Started);
        rig.settled().await;

        let complete = rig.heard.complete.lock_ignore_poison();
        assert_eq!(complete.len(), 1, "{:?}", rig.heard.errors.lock_ignore_poison());
        assert_eq!(complete[0].operation_id, id.as_str(), "one operation, one id");
        assert_eq!(rig.dir.join("from/a.txt").exists(), !is_move);
        assert!(rig.dir.join("to/a.txt").exists() && rig.dir.join("to/b.txt").exists());
        assert_eq!(rig.journaled(), 1);
    }
}

/// Its row reads as it will once the checks are over: an extract as one, and a copy into a zip as a copy.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_row_says_from_the_start_what_the_operation_does() {
    for is_extract in [false, true] {
        let rig = Rig::new();
        let mut asked = rig.asked(false, &["from/a.txt"], "to");
        asked.config.is_extract = is_extract;
        let _held = rig.begin(asked).await;
        let rows = rig.engine.list_operations();
        assert_eq!(rows[0].items.as_ref().map(|items| items.extracts), Some(is_extract));
    }
    for (is_move, edit) in [(false, WriteOperationType::Copy), (true, WriteOperationType::Move)] {
        let rig = Rig::new();
        let zip: Arc<dyn Volume> = Arc::new(InMemoryVolume::new("Zip"));
        let to = app_path_of(&rig.dir.join("to"));
        rig.engine.volumes().route(&to, RoutedKind::Archive, zip);
        let held = rig.begin(rig.asked(is_move, &["from/a.txt"], "to")).await;
        held.id();
        let rows = rig.engine.list_operations();
        assert_eq!(rows[0].operation_type, WriteOperationType::ArchiveEdit);
        assert_eq!(rows[0].items.as_ref().and_then(|items| items.zip_edit), Some(edit));
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_cancel_before_the_checks_end_leaves_no_trace() {
    for (is_move, rollback) in [(false, false), (false, true), (true, false), (true, true)] {
        let rig = Rig::new();
        let before = rig.everything();
        let held = rig.begin(rig.asked(is_move, &["from/a.txt", "from/album"], "to")).await;
        let id = held.id();

        rig.engine.cancel_write_operation(&id, rollback);

        // It's over before the checks are.
        assert_eq!(rig.heard.settled.lock_ignore_poison().len(), 1);
        rig.assert_no_trace("canceled", &before);
        assert_eq!(held.let_go().await, PreparedAs::Canceled);
        rig.assert_no_trace("and its checks ended", &before);
        let cancelled = rig.heard.cancelled.lock_ignore_poison();
        assert_eq!(cancelled.len(), 1);
        assert_eq!(cancelled[0].operation_id, id.as_str());
        assert_eq!(cancelled[0].files_processed, 0);
        assert!(cancelled[0].rollback.took_nothing_back());
        assert!(rig.heard.errors.lock_ignore_poison().is_empty());
        assert!(rig.engine.kept_operation(&id).is_none(), "there's no rest to move");
    }
}

/// The one nobody hears back from: canceled, then refused. The Cancel is its one ending.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_canceled_start_whose_checks_would_refuse_ends_once() {
    let rig = Rig::new();
    let held = rig.begin(rig.asked(true, &["people/me"], "to")).await;
    rig.engine.cancel_operation(&held.id());
    assert_eq!(held.let_go().await, PreparedAs::Canceled);
    assert!(rig.heard.errors.lock_ignore_poison().is_empty());
    assert_eq!(rig.heard.settled.lock_ignore_poison().len(), 1);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_move_of_the_home_folder_is_refused() {
    for source in ["people/me", "people"] {
        // First in the list or not.
        for sources in [vec![source], vec!["from/a.txt", source]] {
            Rig::refuses(
                &format!("{sources:?}"),
                false,
                |rig| rig.asked(true, &sources, "to"),
                |error| matches!(error, WriteOperationError::HomeFolder { .. }),
            )
            .await;
        }
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_selection_on_several_volumes_is_refused() {
    for is_move in [false, true] {
        Rig::refuses(
            &format!("several volumes, is a move: {is_move}"),
            false,
            |rig| {
                let snapshot: Arc<dyn Volume> = Arc::new(InMemoryVolume::new("Snapshot"));
                let album = app_path_of(&rig.dir.join("from/album"));
                rig.engine.volumes().route(&album, RoutedKind::Archive, snapshot);
                rig.asked(is_move, &["from/a.txt", "from/album/inside"], "to")
            },
            |error| matches!(error, WriteOperationError::SourcesSpanVolumes { .. }),
        )
        .await;
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_folder_moved_or_copied_into_itself_is_refused() {
    for is_move in [false, true] {
        let make = |rig: &Rig| rig.asked(is_move, &["from/a.txt", "from/album"], "from/album/inside");
        assert_ends_refused(make, |error| {
            matches!(error, WriteOperationError::DestinationInsideSource { .. })
        })
        .await;
    }
}

/// The destination is a link that leads back into the folder.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_link_that_leads_back_into_the_folder_is_refused() {
    if cmdr_fs::testing::skip_without_symlinks() {
        return;
    }
    for is_move in [false, true] {
        let make = |rig: &Rig| {
            let (inside, link) = (rig.dir.join("from/album/inside"), rig.dir.join("back"));
            cmdr_fs::testing::symlink(inside, &link).expect("symlink");
            rig.asked(is_move, &["from/album"], "back")
        };
        assert_ends_refused(make, |error| {
            matches!(error, WriteOperationError::DestinationInsideSource { .. })
        })
        .await;
    }
}

/// What the running operation finds out by itself: through either door it starts, and ends so.
async fn assert_ends_refused(make: impl Fn(&Rig) -> Asked, is_it: impl Fn(&WriteOperationError) -> bool) {
    for early in [false, true] {
        let rig = Rig::new();
        let asked = make(&rig);
        let before = rig.everything();
        if early {
            assert_eq!(rig.begin(asked).await.let_go().await, PreparedAs::Started);
        } else {
            rig.start(asked).await.expect("it starts");
        }
        rig.settled().await;
        let errors = rig.heard.errors.lock_ignore_poison();
        assert_eq!(errors.len(), 1, "early: {early}");
        assert!(is_it(&errors[0].error), "early: {early}: {:?}", errors[0].error);
        assert_eq!(rig.everything(), before, "early: {early}: nothing was touched");
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_read_only_place_is_refused_before_the_id() {
    for is_move in [false, true] {
        Rig::refuses(
            &format!("into a snapshot, is a move: {is_move}"),
            true,
            |rig| {
                let snapshot: Arc<dyn Volume> = Arc::new(InMemoryVolume::new("Snapshot"));
                let to = app_path_of(&rig.dir.join("to"));
                rig.engine.volumes().route(&to, RoutedKind::GitPortal, snapshot);
                rig.asked(is_move, &["from/a.txt"], "to")
            },
            |error| {
                let side = ReadOnlySide::Destination;
                matches!(error, WriteOperationError::ReadOnlyDevice { side: at, .. } if *at == side)
            },
        )
        .await;
    }
    Rig::refuses(
        "a move out of a snapshot",
        true,
        |rig| {
            let snapshot: Arc<dyn Volume> = Arc::new(InMemoryVolume::new("Snapshot"));
            let album = app_path_of(&rig.dir.join("from/album"));
            rig.engine.volumes().route(&album, RoutedKind::GitPortal, snapshot);
            rig.asked(true, &["from/album/inside"], "to")
        },
        |error| {
            let side = ReadOnlySide::Source;
            matches!(error, WriteOperationError::ReadOnlyDevice { side: at, .. } if *at == side)
        },
    )
    .await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_volume_thats_gone_and_a_place_that_isnt_there_are_refused_before_the_id() {
    for is_move in [false, true] {
        let asked = |rig: &Rig| rig.asked(is_move, &["from/a.txt"], "to");
        let gone = |rig: &Rig| Asked {
            to: "gone",
            ..asked(rig)
        };
        let any = |_: &WriteOperationError| true;
        Rig::refuses("the destination's volume is gone", true, gone, any).await;
        let gone = |rig: &Rig| Asked {
            from: "gone",
            ..asked(rig)
        };
        Rig::refuses("the source's volume is gone", true, gone, any).await;
        let climbs = |rig: &Rig| Asked {
            dest: format!("{}/../x", asked(rig).dest),
            ..asked(rig)
        };
        let no_such = |error: &WriteOperationError| matches!(error, WriteOperationError::DestinationNotFound { .. });
        Rig::refuses("a place that climbs", true, climbs, no_such).await;
    }
}

/// With nobody watching it, a start says no itself: typed, once, and nothing else to hear. Its id is known
/// to its caller before its row is out all the same.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn one_that_answers_after_its_checks_hears_every_refusal() {
    use std::sync::Mutex;
    for (sources, unread) in [
        (vec!["people/me"], false),
        (vec!["from/a.txt"], true),
        (vec!["from/a.txt"], false),
    ] {
        let rig = Rig::new();
        let mut asked = rig.asked(true, &sources, "to");
        asked.config.answers_after_checks = true;
        let before = rig.everything();
        let sources = app_paths_of(&asked.sources);
        let told = Arc::new(Mutex::new(Vec::new()));
        let (hears_id, hears_end) = (Arc::clone(&told), Arc::clone(&told));
        let engine = (*rig.engine).clone();
        let transfer = EarlyTransfer {
            events: Arc::clone(&rig.heard) as Arc<dyn OperationEventSink>,
            source_volume_id: root_volume_id(),
            item_count: 1,
            first_sources: sources.clone(),
            dest_volume_id: root_volume_id(),
            dest_path: asked.dest,
            config: asked.config,
            initiator: Initiator::User,
            with_id: Box::new(move |id| {
                assert!(engine.list_operations().is_empty(), "before anyone sees it");
                hears_id.lock_ignore_poison().push((id.clone(), None));
                Box::new(move |config| {
                    if unread {
                        return Err(WriteOperationError::SourceNotFound { path: "x/../y".into() });
                    }
                    let says = Box::new(move |id: &OperationId, prepared| {
                        hears_end.lock_ignore_poison().push((id.clone(), Some(prepared)));
                    });
                    Ok((sources, config, says))
                })
            }),
        };

        let answer = transfer.begin_move(&rig.engine).await;

        let told = told.lock_ignore_poison().clone();
        match answer {
            Ok(started) => {
                let id = OperationId::from_wire(started.operation_id.as_str());
                assert_eq!(told, [(id.clone(), None), (id, Some(PreparedAs::Started))]);
                rig.settled().await;
                assert!(rig.dir.join("to/a.txt").exists());
            }
            Err(refused) => {
                match unread {
                    true => assert!(matches!(refused, WriteOperationError::SourceNotFound { .. })),
                    false => assert!(matches!(refused, WriteOperationError::HomeFolder { .. })),
                }
                assert_eq!(told.len(), if unread { 1 } else { 2 });
                assert!(rig.heard.errors.lock_ignore_poison().is_empty(), "said once");
                assert!(rig.heard.settled.lock_ignore_poison().is_empty(), "said once");
                rig.assert_no_trace("refused", &before);
            }
        }
    }
}

/// A list the app can't read is the operation's ending too.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_list_that_cant_be_read_ends_the_operation() {
    let rig = Rig::new();
    let before = rig.everything();
    let transfer = EarlyTransfer {
        events: Arc::clone(&rig.heard) as Arc<dyn OperationEventSink>,
        source_volume_id: root_volume_id(),
        item_count: 1,
        first_sources: vec![app_path_of(&rig.dir.join("from/a.txt"))],
        dest_volume_id: root_volume_id(),
        dest_path: app_path_of(&rig.dir.join("to")).wire().into_owned(),
        config: VolumeCopyConfig::default(),
        initiator: Initiator::User,
        with_id: Box::new(|_| Box::new(|_| Err(WriteOperationError::SourceNotFound { path: "x/../y".into() }))),
    };
    transfer.begin_move(&rig.engine).await.expect("it has its id");
    rig.settled().await;
    let errors = rig.heard.errors.lock_ignore_poison();
    assert!(matches!(errors[0].error, WriteOperationError::SourceNotFound { .. }));
    rig.assert_no_trace("unread", &before);
}

/// The checks panic: the operation still ends, once.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_panic_in_the_checks_still_ends_the_operation() {
    let rig = Rig::new();
    let before = rig.everything();
    let transfer = EarlyTransfer {
        events: Arc::clone(&rig.heard) as Arc<dyn OperationEventSink>,
        source_volume_id: root_volume_id(),
        item_count: 1,
        first_sources: vec![app_path_of(&rig.dir.join("from/a.txt"))],
        dest_volume_id: root_volume_id(),
        dest_path: app_path_of(&rig.dir.join("to")).wire().into_owned(),
        config: VolumeCopyConfig::default(),
        initiator: Initiator::User,
        with_id: Box::new(|_| Box::new(|_| panic!("on purpose"))),
    };
    transfer.begin_copy(&rig.engine).await.expect("it has its id");
    rig.settled().await;
    assert_eq!(rig.heard.errors.lock_ignore_poison().len(), 1);
    rig.assert_no_trace("panicked", &before);
}

/// Everyone else's door shows its operation while it's being checked, and a Cancel there stops it: the
/// caller hears it started, and it ended as canceled. The stop comes from inside the checks: a share
/// they connect arrives.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_agents_start_can_be_canceled_while_its_checked() {
    use crate::host::OperationVolumes;
    for is_move in [false, true] {
        let rig = Rig::new();
        let share: Arc<dyn Volume> = Arc::new(InMemoryVolume::new("Share").with_space_info(1_000_000, 1_000_000));
        let (id, root) = (test_volume_id("share"), share.root().to_owned());
        rig.engine.volumes().register(&id, Arc::clone(&share));
        rig.engine.volumes().play_share(&id, &root, Ok(share));
        let engine = (*rig.engine).clone();
        rig.engine.volumes().on_volume_arrival(Box::new(move |_| {
            for row in engine.list_operations() {
                assert_eq!(row.status, LifecycleStatus::Running);
                engine.cancel_operation(&OperationId::from_wire(row.operation_id.as_str()));
            }
        }));
        let before = rig.everything();
        let asked = Asked {
            to: "share",
            dest: "/".into(),
            ..rig.asked(is_move, &["from/a.txt"], "to")
        };

        let started = rig.start(asked).await.expect("it had started");

        let expected = match is_move {
            true => WriteOperationType::Move,
            false => WriteOperationType::Copy,
        };
        assert_eq!(started.operation_type, expected);
        let cancelled = rig.heard.cancelled.lock_ignore_poison();
        assert_eq!(cancelled.len(), 1, "is a move: {is_move}");
        assert_eq!(cancelled[0].operation_id, started.operation_id);
        assert_eq!(rig.heard.settled.lock_ignore_poison().len(), 1);
        rig.assert_no_trace("an agent's", &before);
    }
}

/// Asks for the scan preview `id` over `from/`, as the dialog did right before its copy.
async fn ask_for_preview(rig: &Rig, id: &str) {
    let sink = Arc::new(crate::event_sinks::CollectorScanPreviewSink::new());
    let started = rig.engine.start_scan_preview(
        sink,
        id.to_string(),
        vec![app_path_of(&rig.dir.join("from"))],
        root_volume_id(),
        50,
        crate::types::ScanPreviewPurpose::Transfer,
        cmdr_fs::os_junk_files::OsJunkFiles::Include,
    );
    started.await.expect("it answers");
}

/// Nothing walks for `id`, and nothing it counted stays.
fn assert_nobody_walks(rig: &Rig, id: &str, what: &str) {
    let previews = rig.engine.stores().previews();
    assert!(previews.in_flight_state(id).is_none(), "{what}: nothing walks");
    assert!(
        rig.engine.get_scan_preview_totals(id).is_none(),
        "{what}: and nothing is kept"
    );
}

/// The window hands its dialog's preview over with the start and never frees it after that (#1975). One
/// refused before it could claim the preview lets it go, whichever of the two the engine heard of first.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_refused_start_leaves_no_preview_walking() {
    for (sources, to) in [("people", "root"), ("from/a.txt", "gone")] {
        for preview_first in [true, false] {
            let what = format!("{sources} to {to}, its preview first: {preview_first}");
            let rig = Rig::new();
            let mut asked = Asked {
                to,
                ..rig.asked(true, &[sources], "to")
            };
            asked.config.preview_id = Some("p".into());
            if preview_first {
                ask_for_preview(&rig, "p").await;
            }
            let held = rig.begin(asked).await;
            if held.started.is_ok() {
                assert_eq!(held.let_go().await, PreparedAs::Refused, "{what}");
            }
            if !preview_first {
                ask_for_preview(&rig, "p").await;
            }
            assert_nobody_walks(&rig, "p", &what);
        }
    }
}

/// A compress has no early id, and its dialog hands its preview over all the same.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_refused_compress_leaves_no_preview_walking() {
    for preview_first in [true, false] {
        let rig = Rig::new();
        let config = VolumeCopyConfig {
            preview_id: Some("p".into()),
            ..VolumeCopyConfig::default()
        };
        if preview_first {
            ask_for_preview(&rig, "p").await;
        }
        let refused = rig.engine.start_volume_compress(
            Arc::clone(&rig.heard) as Arc<dyn OperationEventSink>,
            root_volume_id(),
            app_paths_of(&[rig.dir.join("from/a.txt")]),
            test_volume_id("gone"),
            "/all.zip".into(),
            config,
            None,
            Initiator::User,
        );
        refused.await.expect_err("the drive is gone");
        if !preview_first {
            ask_for_preview(&rig, "p").await;
        }
        assert_nobody_walks(&rig, "p", &format!("its preview first: {preview_first}"));
    }
}

/// A Cancel ends the start in the middle of its checks, which then go on to their end. The preview that
/// comes after all that still walks nothing.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_preview_that_comes_after_its_start_was_canceled_walks_nothing() {
    use crate::host::OperationVolumes;
    for is_move in [false, true] {
        let rig = Rig::new();
        let share: Arc<dyn Volume> = Arc::new(InMemoryVolume::new("Share").with_space_info(1_000_000, 1_000_000));
        let (id, root) = (test_volume_id("share"), share.root().to_owned());
        rig.engine.volumes().register(&id, Arc::clone(&share));
        rig.engine.volumes().play_share(&id, &root, Ok(share));
        let engine = (*rig.engine).clone();
        rig.engine.volumes().on_volume_arrival(Box::new(move |_| {
            for row in engine.list_operations() {
                engine.cancel_operation(&OperationId::from_wire(row.operation_id.as_str()));
            }
        }));
        let mut asked = Asked {
            to: "share",
            dest: "/".into(),
            ..rig.asked(is_move, &["from/a.txt"], "to")
        };
        asked.config.preview_id = Some("p".into());

        rig.start(asked).await.expect("it had started");
        assert_eq!(rig.heard.cancelled.lock_ignore_poison().len(), 1);

        ask_for_preview(&rig, "p").await;
        assert_nobody_walks(&rig, "p", &format!("is a move: {is_move}"));
    }
}
