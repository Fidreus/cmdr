//! Undoing an edit, end to end: the kept original goes back over the file the last save left, and
//! over no other unless the person said so about exactly that one.

use std::collections::HashMap;
use std::future::Future;
use std::path::PathBuf;
use std::pin::Pin;
use std::sync::OnceLock;
use std::time::Duration;

use cmdr_fs::app_path;
use cmdr_fs::metadata::AttributeState;
use cmdr_fs::testing::{TestDir, test_volume_id};
use cmdr_fs::volume::host::same_place::{PlaceLook, PlaceNow};
use cmdr_fs::volume::{InMemoryVolume, SavedAccess, TaggedBy};
use cmdr_operation_log::store::read_operation;
use cmdr_operation_log::types::{NotRollbackableReason, RollbackState};
use cmdr_operation_log::writer::{EditOriginal, EditRecorded};

use super::*;
use crate::CollectorEventSink;
use crate::EditUndone;
use crate::host::KeptOriginals;
use crate::manager::{OperationDescriptor, OperationSummaryText};
use crate::save_back::{EditEntry, SaveBack};
use crate::testing::{TestOperationLog, TestOperations};
use crate::types::{KeptLeftover, RollbackSupport, WriteOperationType};
use cmdr_operation_log::rollback::RollbackRefusal;
use cmdr_operation_log::types::Initiator;

const ORIGINAL: &[u8] = b"as it was before the session";
const EDITED: &[u8] = b"edited";
const THEIRS: &[u8] = b"somebody else's version";
const WAIT: Duration = Duration::from_secs(10);

fn file() -> &'static AppPath {
    app_path!("/etc/site.conf")
}

fn server_id() -> VolumeId {
    test_volume_id("server")
}

/// The host's answer: what each edit started from, and a click to make when it's asked.
#[derive(Default)]
struct Kept {
    originals: Mutex<HashMap<OperationId, PathBuf>>,
    /// The place the session knows the file by.
    place: Mutex<Option<PlaceLook>>,
    /// What the place was known by after the original went back.
    place_after: Mutex<Option<PlaceLook>>,
    cancels_when_asked: OnceLock<crate::Operations>,
    /// How many operations held this server to its place when an original was asked for.
    held_when_asked: OnceLock<(Arc<InMemoryVolume>, Mutex<Vec<usize>>)>,
}

impl KeptOriginals for Kept {
    fn original_of<'a>(&'a self, op_id: &'a OperationId) -> Pin<Box<dyn Future<Output = Option<PathBuf>> + Send + 'a>> {
        Box::pin(async move {
            if let Some(engine) = self.cancels_when_asked.get() {
                for row in engine.list_operations() {
                    engine.cancel_operation(&OperationId::from_wire(row.operation_id));
                }
            }
            if let Some((server, held)) = self.held_when_asked.get() {
                held.lock_ignore_poison().push(server.live_same_place_holds());
            }
            self.originals.lock_ignore_poison().get(op_id).cloned()
        })
    }

    fn place_of(&self, _: &OperationId) -> Option<PlaceLook> {
        self.place.lock_ignore_poison().clone()
    }

    fn went_back(&self, _: &OperationId, _: &VolumeId, landed: &SaveLanded) {
        self.place_after.lock_ignore_poison().clone_from(&landed.place);
    }
}

/// A file opened, edited once, and saved back.
struct Edited {
    engine: TestOperations,
    log: TestOperationLog,
    server: Arc<InMemoryVolume>,
    kept: Arc<Kept>,
    op_id: OperationId,
    _dir: TestDir,
}

impl Edited {
    async fn new(original: EditOriginal) -> Self {
        Self::on(InMemoryVolume::new("Server"), original).await
    }

    async fn on(server: InMemoryVolume, original: EditOriginal) -> Self {
        let log = TestOperationLog::opened("undo-edit");
        let kept = Arc::new(Kept::default());
        let engine = TestOperations::with(|b| b.operation_log(log.log().clone()).kept_originals(kept.clone()));
        let server = Arc::new(server);
        server.create_directory(app_path!("/etc")).await.expect("folder");
        server.create_file(file(), ORIGINAL).await.expect("file");
        let now = server.read_attributes(file()).await.expect("reads");
        let mode = AttributeState {
            mode: Some(0o664),
            ..now
        };
        server.write_attributes(file(), &mode).await.expect("chmod");
        engine
            .volumes()
            .register(&server_id(), Arc::clone(&server) as Arc<dyn Volume>);

        let dir = TestDir::new("undo-edit");
        let op_id = cmdr_operation_log::new_operation_id();
        let original_at = dir.join("original");
        std::fs::write(&original_at, ORIGINAL).expect("kept");
        kept.originals.lock_ignore_poison().insert(op_id.clone(), original_at);
        let snapshot = dir.join("snapshot");
        std::fs::write(&snapshot, EDITED).expect("snapshot");
        let save = SaveBack {
            volume_id: server_id(),
            path: file().to_owned(),
            snapshot,
            over: OriginalLook::of(&server.get_metadata(file()).await.expect("there")),
            place: None,
            entry: Some(EditEntry {
                op_id: op_id.clone(),
                initiator: Initiator::User,
                original,
                puts_original_back: false,
            }),
        };
        let outcome = engine.save_back(save, Arc::new(|_| {})).ended().await;
        let Some(SaveOutcome::Landed(landed)) = outcome else {
            panic!("the edit didn't land: {outcome:?}");
        };
        assert_eq!(landed.entry, Some(EditRecorded::Created));
        Self {
            engine,
            log,
            server,
            kept,
            op_id,
            _dir: dir,
        }
    }

    async fn undo(&self, over: Option<OriginalLook>) -> EditUndone {
        let undo = self
            .engine
            .undo_edit(&self.op_id, Initiator::User, over, Arc::new(CollectorEventSink::new()))
            .expect("it can be undone");
        tokio::time::timeout(WAIT, undo.ended())
            .await
            .expect("it ends")
            .expect("and says how")
    }

    fn refusal(&self) -> RollbackRefusal {
        self.engine
            .undo_edit(&self.op_id, Initiator::User, None, Arc::new(CollectorEventSink::new()))
            .map(|undo| undo.inverse_op_id)
            .expect_err("it's refused")
    }

    fn entry(&self, op_id: &OperationId) -> OperationRow {
        let conn = open_read_connection(self.log.db()).expect("read");
        read_operation(&conn, op_id).expect("read").expect("journaled")
    }

    async fn content(&self) -> Vec<u8> {
        let mut stream = self.server.open_read_stream(file()).await.expect("there");
        let mut bytes = Vec::new();
        while let Some(chunk) = stream.next_chunk().await {
            bytes.extend(chunk.expect("a chunk"));
        }
        bytes
    }

    async fn look(&self) -> OriginalLook {
        OriginalLook::of(&self.server.get_metadata(file()).await.expect("there"))
    }

    fn somebody_saves(&self, bytes: &[u8]) {
        self.server.replace_file_from_outside(file(), bytes.to_vec(), 7);
    }
}

fn reasons(undone: &EditUndone) -> Vec<SkipReason> {
    undone.report.skips.iter().map(|skip| skip.reason).collect()
}

#[tokio::test]
async fn the_original_goes_back_and_the_undo_is_journaled_like_any_other() {
    let edited = Edited::new(EditOriginal::Kept).await;
    let undo = edited
        .engine
        .undo_edit(
            &edited.op_id,
            Initiator::User,
            None,
            Arc::new(CollectorEventSink::new()),
        )
        .expect("it can be undone");
    let inverse = undo.inverse_op_id.clone();
    let undone = undo.ended().await.expect("it says how");

    assert_eq!((undone.report.reversed, undone.report.skipped), (1, 0));
    assert_eq!(edited.content().await, ORIGINAL);
    assert_eq!(undone.landed.expect("it landed").look, edited.look().await);
    let wears = edited.server.read_attributes(file()).await.expect("reads");
    assert_eq!(wears.mode, Some(0o664), "the server file's mode");

    assert_eq!(edited.entry(&edited.op_id).rollback_state, RollbackState::RolledBack);
    let inverse = edited.entry(&inverse);
    assert_eq!(inverse.kind, OpKind::Edit);
    assert_eq!(inverse.rolls_back_op_id, Some(edited.op_id.to_string()));
    assert_eq!(edited.refusal(), RollbackRefusal::AlreadyRolledBack);
}

/// A server that drops meanwhile and comes back as another one never gets the original (#2582).
#[tokio::test]
async fn an_undo_holds_the_server_to_its_place_until_it_ends() {
    let edited = Edited::new(EditOriginal::Kept).await;
    let watched = (Arc::clone(&edited.server), Mutex::new(Vec::new()));
    assert!(edited.kept.held_when_asked.set(watched).is_ok());
    edited.undo(None).await;
    let (server, held) = edited.kept.held_when_asked.get().expect("it was asked");
    assert_eq!(*held.lock_ignore_poison(), [1]);
    cmdr_fs::testing::wait_until_async(WAIT, "the place to be let go of", || {
        server.live_same_place_holds() == 0
    })
    .await;
}

/// ❗ Another server answers under the id, with a file of the very size and date there: only the place
/// tells them apart. Whoever undoes it, the history dialog and an agent too.
#[tokio::test]
async fn an_undo_never_puts_the_original_on_another_server() {
    let server = InMemoryVolume::new("Server");
    server.is_the_place(1);
    let edited = Edited::on(server, EditOriginal::Kept).await;
    let Ok(PlaceNow::Same(home)) = edited.server.place_now(None).await else {
        panic!("it tells");
    };
    *edited.kept.place.lock_ignore_poison() = Some(home.clone());

    edited.server.is_the_place(2);
    let undone = edited.undo(None).await;
    assert!(undone.landed.is_none(), "{:?}", undone.report);
    let events = Arc::new(CollectorEventSink::new());
    let undone = [edited.op_id.clone()];
    edited.engine.undo_operations(&undone, Initiator::Agent, events).await;
    assert_eq!(edited.content().await, EDITED);
    let state = edited.entry(&edited.op_id).rollback_state;
    assert_eq!(state, RollbackState::PartiallyRolledBack, "it's still on offer");

    edited.server.is_the_place(1);
    let undone = edited.undo(None).await;
    assert_eq!(undone.report.reversed, 1);
    assert_eq!(edited.content().await, ORIGINAL);
    let after = edited.kept.place_after.lock_ignore_poison().clone();
    assert_eq!(after, Some(home), "what the place is known by now goes along");
}

/// On an object store the original goes up like any save, so what becomes of the file's access is
/// asked, and said, there too.
#[tokio::test]
async fn on_an_object_store_the_original_goes_back_the_way_a_save_does() {
    let store = InMemoryVolume::new("Store")
        .with_whole_publish()
        .with_version_tags(TaggedBy::Write)
        .with_access(SavedAccess::Unsure);
    let edited = Edited::on(store, EditOriginal::Kept).await;
    let undone = edited.undo(None).await;
    assert_eq!(edited.content().await, ORIGINAL);
    assert!(undone.landed.expect("it landed").unsure.access);
    let said = edited.engine.events().leftovers_kept.lock_ignore_poison().clone();
    let kept: Vec<_> = said
        .into_iter()
        .map(|notice| (notice.volume_name, notice.kept))
        .collect();
    let name = "site.conf".to_owned();
    let unsure = ("Store".to_owned(), KeptLeftover::AttributesUnsure { name });
    assert_eq!(kept, [unsure], "an undo from the history has no row to say it in");
}

/// The history dialog's own Roll back takes the same road.
#[tokio::test]
async fn a_plain_roll_back_puts_the_original_back_too() {
    let edited = Edited::new(EditOriginal::Kept).await;
    let report = edited
        .engine
        .undo_operations(
            std::slice::from_ref(&edited.op_id),
            Initiator::User,
            Arc::new(CollectorEventSink::new()),
        )
        .await;
    assert_eq!(edited.content().await, ORIGINAL, "{report:?}");
}

#[tokio::test]
async fn a_file_changed_since_stays_until_the_person_says_so_about_that_file() {
    let edited = Edited::new(EditOriginal::Kept).await;
    edited.somebody_saves(THEIRS);

    let undone = edited.undo(None).await;
    assert_eq!(reasons(&undone), [SkipReason::Drift]);
    assert!(undone.landed.is_none());
    assert_eq!(edited.content().await, THEIRS);
    let state = edited.entry(&edited.op_id).rollback_state;
    assert_eq!(state, RollbackState::PartiallyRolledBack, "it's still on offer");

    // Shown one version, the person says yes. Meanwhile there's another.
    let shown = edited.look().await;
    edited.somebody_saves(b"yet another version");
    let undone = edited.undo(Some(shown)).await;
    assert_eq!(reasons(&undone), [SkipReason::Drift]);
    assert_eq!(edited.content().await, b"yet another version");

    let undone = edited.undo(Some(edited.look().await)).await;
    assert_eq!(undone.report.reversed, 1);
    assert_eq!(edited.content().await, ORIGINAL);
}

#[tokio::test]
async fn a_file_that_was_deleted_stays_deleted() {
    let edited = Edited::new(EditOriginal::Kept).await;
    edited.server.delete(file()).await.expect("deleted");
    let undone = edited.undo(None).await;
    assert_eq!(reasons(&undone), [SkipReason::Vanished]);
    assert!(edited.server.get_metadata(file()).await.is_err());
}

/// The OS cleared its temp folder before anyone noticed: the undo finds nothing, and the entry stops
/// offering it.
#[tokio::test]
async fn an_original_thats_gone_ends_the_offer() {
    let edited = Edited::new(EditOriginal::Kept).await;
    edited.kept.originals.lock_ignore_poison().clear();

    let undone = edited.undo(None).await;

    assert_eq!(reasons(&undone), [SkipReason::KeptOriginalGone]);
    assert_eq!(edited.content().await, EDITED);
    let gone = NotRollbackableReason::OriginalNoLongerKept;
    let entry = edited.entry(&edited.op_id);
    assert_eq!(entry.rollback_state, RollbackState::NotRollbackable);
    assert_eq!(entry.not_rollbackable_reason, Some(gone));
    assert_eq!(edited.refusal(), RollbackRefusal::NotRollbackable(gone));
}

#[tokio::test]
async fn an_edit_whose_original_was_never_kept_refuses_with_its_reason() {
    for (original, reason) in [
        (EditOriginal::TooBig, NotRollbackableReason::OriginalTooBig),
        (EditOriginal::Off, NotRollbackableReason::OriginalsOff),
    ] {
        let edited = Edited::new(original).await;
        assert_eq!(edited.refusal(), RollbackRefusal::NotRollbackable(reason));
        assert_eq!(edited.content().await, EDITED);
    }
}

#[tokio::test]
async fn a_canceled_undo_leaves_the_edit_and_can_run_again() {
    let edited = Edited::new(EditOriginal::Kept).await;
    let engine: crate::Operations = edited.engine.clone();
    edited.kept.cancels_when_asked.set(engine).ok().expect("set once");

    let undone = edited.undo(None).await;

    assert!(undone.report.canceled, "{:?}", undone.report);
    assert_eq!(edited.content().await, EDITED);
    assert_eq!(edited.entry(&edited.op_id).rollback_state, RollbackState::Rollbackable);
}

/// Like the saves it undoes, it waits behind no transfer to the same server.
#[tokio::test]
async fn an_undo_never_waits_behind_a_transfer() {
    let edited = Edited::new(EditOriginal::Kept).await;
    let descriptor = OperationDescriptor {
        operation_id: cmdr_operation_log::new_operation_id(),
        operation_type: WriteOperationType::Copy,
        lanes: vec![edited.server.lane_key()],
        volume_ids: vec![server_id()],
        summary: OperationSummaryText::default(),
        footprint: Footprint::nothing(),
        rollback_support: RollbackSupport::Supported,
        preview_id: None,
        reverses: None,
    };
    let forever =
        |_: crate::Operations| -> Pin<Box<dyn Future<Output = ()> + Send>> { Box::pin(std::future::pending()) };
    edited
        .engine
        .manager()
        .spawn_managed(descriptor, edited.engine.new_state(), Box::new(forever));

    assert_eq!(edited.undo(None).await.report.reversed, 1);
    assert_eq!(edited.content().await, ORIGINAL);
}

/// ❗ Nor does "Start now" put it beside a save of the same file, whatever a person says: the two take
/// turns. Beside anything else nobody has to be asked, since an edit's undo knows its one file.
#[tokio::test]
async fn an_undo_never_starts_beside_a_save_of_the_same_file() {
    use crate::manager::StartNowOutcome;
    use crate::save_back::turn_at_edited_file;
    let edited = Edited::new(EditOriginal::Kept).await;
    let manager = edited.engine.manager();
    let hold = |footprint: Footprint, lane| {
        let id = cmdr_operation_log::new_operation_id();
        let descriptor = OperationDescriptor {
            operation_id: id.clone(),
            operation_type: WriteOperationType::Edit,
            lanes: vec![lane],
            volume_ids: vec![server_id()],
            summary: OperationSummaryText::default(),
            footprint,
            rollback_support: RollbackSupport::WholeFileSave,
            preview_id: None,
            reverses: None,
        };
        let forever =
            |_: crate::Operations| -> Pin<Box<dyn Future<Output = ()> + Send>> { Box::pin(std::future::pending()) };
        manager.spawn_managed(descriptor, edited.engine.new_state(), Box::new(forever));
        id
    };
    let turn = || turn_at_edited_file(edited.engine.volumes().as_ref(), &server_id(), file());
    let undo = || {
        edited
            .engine
            .undo_edit(
                &edited.op_id,
                Initiator::User,
                None,
                Arc::new(CollectorEventSink::new()),
            )
            .expect("it can be undone")
    };
    let start = |undo: &crate::rollback::EditUndo, confirmed| {
        edited.engine.start_queued_operation_now(&undo.inverse_op_id, confirmed)
    };

    let (lane, footprint) = turn();
    let save = hold(footprint, lane);
    let waiting = undo();
    for confirmed in [false, true] {
        assert_eq!(start(&waiting, confirmed), StartNowOutcome::RewritesSameFile);
    }
    assert_eq!(edited.content().await, EDITED);
    edited.engine.cancel_operation(&waiting.inverse_op_id);
    let _ = tokio::time::timeout(WAIT, waiting.ended()).await.expect("it ends");
    manager.on_settled(&save);

    let elsewhere = Footprint::changing(vec!["/etc/hosts".to_owned()]);
    let other = hold(elsewhere, turn().0);
    let waiting = undo();
    assert_eq!(start(&waiting, false), StartNowOutcome::Started);
    let undone = tokio::time::timeout(WAIT, waiting.ended())
        .await
        .expect("it ends")
        .expect("and says how");
    assert_eq!(undone.report.reversed, 1);
    assert_eq!(edited.content().await, ORIGINAL);
    manager.on_settled(&other);
}

// ── A file inside a zip ──────────────────────────────────────────────────────

mod in_a_zip {
    use std::io::{Read as _, Write as _};

    use cmdr_archive::mutator::{self, AddEntry, AddSource, Changeset, NoHooks};
    use cmdr_archive::{ArchiveFormat, ArchiveVolume};
    use cmdr_fs::app_path::AppPathBuf;
    use cmdr_fs::volume::host::VolumeHost;
    use cmdr_fs::volume::{RoutedKind, root_volume_id};
    use zip::write::SimpleFileOptions;
    use zip::{ZipArchive, ZipWriter};

    use super::*;

    const EDITED_FILE: &str = "docs/site.conf";
    const OTHER: &str = "other.txt";

    /// A zip on the local disk whose file was opened, edited once, and saved back.
    struct EditedInZip {
        engine: TestOperations,
        zip: PathBuf,
        op_id: OperationId,
        _log: TestOperationLog,
        _dir: TestDir,
    }

    impl EditedInZip {
        async fn new() -> Self {
            let dir = TestDir::new("undo-edit-in-zip");
            let zip = dir.join("a.zip");
            let mut writer = ZipWriter::new(std::fs::File::create(&zip).expect("create"));
            for (name, bytes) in [(EDITED_FILE, ORIGINAL), (OTHER, b"other")] {
                writer.start_file(name, SimpleFileOptions::default()).expect("start");
                writer.write_all(bytes).expect("write");
            }
            writer.finish().expect("finish");

            let log = TestOperationLog::opened("undo-edit-in-zip");
            let kept = Arc::new(Kept::default());
            let engine = TestOperations::with(|b| b.operation_log(log.log().clone()).kept_originals(kept.clone()));
            engine.register_local_root();
            let root = crate::testing::app_path_of(&zip);
            let host = VolumeHost::builder().runtime(tokio::runtime::Handle::current()).build();
            let drive = crate::host::testing::scratch_disk_root();
            let archive: Arc<dyn Volume> =
                Arc::new(ArchiveVolume::new_at(drive, root.clone(), ArchiveFormat::Zip, host));
            engine.volumes().route(&root, RoutedKind::Archive, Arc::clone(&archive));

            let op_id = cmdr_operation_log::new_operation_id();
            let original_at = dir.join("original");
            std::fs::write(&original_at, ORIGINAL).expect("kept");
            kept.originals.lock_ignore_poison().insert(op_id.clone(), original_at);
            let snapshot = dir.join("snapshot");
            std::fs::write(&snapshot, EDITED).expect("snapshot");
            let path = AppPathBuf::from_wire(&format!("{}/{EDITED_FILE}", root.wire())).expect("a path");
            let save = SaveBack {
                volume_id: root_volume_id(),
                over: OriginalLook::at(&*archive, &path).await.expect("there").0,
                path,
                snapshot,
                place: None,
                entry: Some(EditEntry {
                    op_id: op_id.clone(),
                    initiator: Initiator::User,
                    original: EditOriginal::Kept,
                    puts_original_back: false,
                }),
            };
            let outcome = engine.save_back(save, Arc::new(|_| {})).ended().await;
            assert!(matches!(outcome, Some(SaveOutcome::Landed(_))), "{outcome:?}");
            Self {
                engine,
                zip,
                op_id,
                _log: log,
                _dir: dir,
            }
        }

        async fn undo(&self, over: Option<OriginalLook>) -> EditUndone {
            let events = Arc::new(CollectorEventSink::new());
            let undo = self.engine.undo_edit(&self.op_id, Initiator::User, over, events);
            let ended = tokio::time::timeout(WAIT, undo.expect("it can be undone").ended()).await;
            ended.expect("it ends").expect("and says how")
        }

        fn read(&self, name: &str) -> Vec<u8> {
            let mut zip = ZipArchive::new(std::fs::File::open(&self.zip).expect("open")).expect("whole");
            let mut bytes = Vec::new();
            let mut entry = zip.by_name(name).expect("there");
            entry.read_to_end(&mut bytes).expect("reads");
            bytes
        }

        fn somebody_saves(&self, name: &str) {
            let changes = Changeset {
                adds: vec![AddEntry {
                    inner_path: name.to_owned(),
                    source: AddSource::Bytes(THEIRS.to_vec()),
                }],
                replaced_files: vec![name.to_owned()],
                ..Changeset::default()
            };
            mutator::apply(&self.zip, &changes, &NoHooks).expect("saved");
        }

        async fn look(&self) -> OriginalLook {
            let host = VolumeHost::builder().runtime(tokio::runtime::Handle::current()).build();
            let root = crate::testing::app_path_of(&self.zip);
            let path = AppPathBuf::from_wire(&format!("{}/{EDITED_FILE}", root.wire())).expect("a path");
            let drive = crate::host::testing::scratch_disk_root();
            let archive = ArchiveVolume::new_at(drive, root, ArchiveFormat::Zip, host);
            OriginalLook::at(&archive, &path).await.expect("there").0
        }
    }

    fn left_for(undone: &EditUndone) -> Vec<SkipReason> {
        undone.report.skips.iter().map(|skip| skip.reason).collect()
    }

    /// Whatever else happened to the zip since.
    #[tokio::test]
    async fn the_original_goes_back_into_the_zip_and_nothing_else_changes() {
        let edited = EditedInZip::new().await;
        assert_eq!(edited.read(EDITED_FILE), EDITED);
        edited.somebody_saves(OTHER);
        let undone = edited.undo(None).await;
        assert_eq!(left_for(&undone), []);
        assert_eq!(undone.landed.map(|landed| landed.look), Some(edited.look().await));
        assert_eq!(edited.read(EDITED_FILE), ORIGINAL);
        assert_eq!(edited.read(OTHER), THEIRS);
    }

    #[tokio::test]
    async fn a_file_somebody_changed_goes_only_with_a_yes_to_that_one() {
        let edited = EditedInZip::new().await;
        edited.somebody_saves(EDITED_FILE);
        let undone = edited.undo(None).await;
        assert_eq!(left_for(&undone), [SkipReason::Drift]);
        assert_eq!(edited.read(EDITED_FILE), THEIRS);

        let undone = edited.undo(Some(edited.look().await)).await;
        assert_eq!(left_for(&undone), []);
        assert_eq!(edited.read(EDITED_FILE), ORIGINAL);
    }

    #[tokio::test]
    async fn a_zip_thats_gone_isnt_brought_back() {
        let edited = EditedInZip::new().await;
        std::fs::remove_file(&edited.zip).expect("removed");
        let undone = edited.undo(None).await;
        assert!(undone.landed.is_none());
        assert_eq!(left_for(&undone).len(), 1);
        assert!(!edited.zip.exists());
    }
}
