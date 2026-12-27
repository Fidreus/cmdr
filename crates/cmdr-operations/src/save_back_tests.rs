//! A save back to the server: it lands whole over the file it was made from and no other, a cancel
//! or a drop at any step leaves the server with one whole file, and it waits behind no transfer.

use std::sync::OnceLock;

use cmdr_fs::app_path;
use cmdr_fs::metadata::{AttributeRefusal, AttributeState, AttributeWriteError, OwnerIds};
use cmdr_fs::testing::{TestDir, test_volume_id, wait_until_async};
use cmdr_fs::volume::{BackendKind, InMemoryVolume, SavedAccess, TaggedBy};
use cmdr_operation_log::store::{OperationRow, open_read_connection, read_operation};
use cmdr_operation_log::types::{OpKind, RollbackState};

use super::*;
use crate::outage_slot::OutagePolicy;
use crate::testing::{TestOperationLog, TestOperations, app_path_buf};
use crate::transfer::outage_volume_test_support::{OutageVolume, RenameDrop};
use crate::types::{KeptLeftover, LifecycleStatus};

const FILE: &str = "/etc/site.conf";
const BESIDE: &str = "/etc/site (my edit).conf";
const OLD: &[u8] = b"the version on the server";
const NEW: &[u8] = b"the version from the editor, longer";
const THEIRS: &[u8] = b"somebody else's";
const WAIT: Duration = Duration::from_secs(10);
const CADENCE: &[Duration] = &[Duration::from_millis(10), Duration::from_millis(20)];

fn file() -> &'static AppPath {
    app_path!("/etc/site.conf")
}

struct Rig {
    engine: TestOperations,
    /// Only for a cell that reads the journal ([`Rig::journaled`]): a fresh database costs a Windows runner up to
    /// 200 ms, and a sweep makes a rig per case.
    log: Option<TestOperationLog>,
    server: Arc<InMemoryVolume>,
    dir: TestDir,
}

impl Rig {
    async fn new() -> Self {
        Self::on(InMemoryVolume::new("Server")).await
    }

    async fn on_a_store() -> Self {
        Self::on(a_store()).await
    }

    async fn journaled() -> Self {
        let log = TestOperationLog::opened("save-back");
        let engine = TestOperations::journaling_into(&log);
        Self::with(InMemoryVolume::new("Server"), engine, Some(log)).await
    }

    async fn on(server: InMemoryVolume) -> Self {
        Self::with(server, TestOperations::new(), None).await
    }

    async fn with(server: InMemoryVolume, engine: TestOperations, log: Option<TestOperationLog>) -> Self {
        let server = Arc::new(server);
        server.create_directory(app_path!("/etc")).await.expect("folder");
        server.create_file(file(), OLD).await.expect("file");
        engine
            .volumes()
            .register(&server_id(), Arc::clone(&server) as Arc<dyn Volume>);
        Self {
            engine,
            log,
            server,
            dir: TestDir::new("save-back"),
        }
    }

    fn snapshot(&self, bytes: &[u8]) -> PathBuf {
        let path = self
            .dir
            .join(format!("snapshot-{}", cmdr_operation_log::new_operation_id()));
        std::fs::write(&path, bytes).expect("snapshot");
        path
    }

    async fn look(&self) -> OriginalLook {
        look_at(&self.server).await
    }

    async fn save(&self) -> SaveBack {
        SaveBack {
            volume_id: server_id(),
            path: file().to_owned(),
            snapshot: self.snapshot(NEW),
            over: self.look().await,
            place: None,
            entry: None,
        }
    }

    /// Saves `bytes` beside the file.
    fn beside(&self, bytes: &[u8]) -> StartedSave {
        let (engine, snapshot) = (&self.engine, self.snapshot(bytes));
        engine.save_beside(server_id(), file().to_owned(), None, None, snapshot, Arc::new(quiet))
    }

    /// Runs one save to its end, with `on_progress` hearing it.
    async fn run(&self, save: SaveBack, on_progress: impl Fn(SaveProgress) + Send + Sync + 'static) -> SaveOutcome {
        ended(self.engine.save_back(save, Arc::new(on_progress))).await
    }

    async fn mode(&self, mode: u32) {
        let now = self.server.read_attributes(file()).await.expect("reads");
        let to = AttributeState {
            mode: Some(mode),
            ..now
        };
        self.server.write_attributes(file(), &to).await.expect("chmod");
    }

    async fn assert_only(&self, bytes: &[u8]) {
        assert_eq!(read(&self.server, file()).await.as_deref(), Some(bytes));
        assert_eq!(names(&self.server).await, ["site.conf"], "nothing beside it");
    }

    fn db(&self) -> &Path {
        self.log.as_ref().expect("a journaled rig").db()
    }

    fn entry(&self, op_id: &OperationId) -> Option<OperationRow> {
        let conn = open_read_connection(self.db()).expect("read");
        read_operation(&conn, op_id).expect("read")
    }
}

/// An object store: it publishes every write whole, and has no rename but a copy.
fn a_store() -> InMemoryVolume {
    InMemoryVolume::new("Store")
        .with_whole_publish()
        .with_renames_by_copy()
        .with_version_tags(TaggedBy::Write)
}

fn server_id() -> VolumeId {
    test_volume_id("server")
}

async fn look_at(server: &InMemoryVolume) -> OriginalLook {
    OriginalLook::of(&server.get_metadata(file()).await.expect("there"))
}

async fn ended(save: StartedSave) -> SaveOutcome {
    tokio::time::timeout(WAIT, save.ended())
        .await
        .expect("the save ends")
        .expect("and says how")
}

async fn read(server: &InMemoryVolume, path: &AppPath) -> Option<Vec<u8>> {
    let mut stream = server.open_read_stream(path).await.ok()?;
    let mut bytes = Vec::new();
    while let Some(chunk) = stream.next_chunk().await {
        bytes.extend(chunk.expect("a chunk"));
    }
    Some(bytes)
}

async fn names(server: &InMemoryVolume) -> Vec<String> {
    let entries = server.list_directory(app_path!("/etc"), None).await.expect("lists");
    let mut names: Vec<String> = entries.into_iter().map(|e| e.name.wire().into_owned()).collect();
    names.sort();
    names
}

#[track_caller]
fn landed_as(outcome: SaveOutcome) -> SaveLanded {
    match outcome {
        SaveOutcome::Landed(landed) => landed,
        other => panic!("it didn't land: {other:?}"),
    }
}

/// Which of the two saves goes up.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Which {
    Over,
    Beside,
}

fn quiet(_: SaveProgress) {}

/// Runs its action the first time it's asked to.
struct Once(OnceLock<()>);

impl Once {
    fn new() -> Self {
        Self(OnceLock::new())
    }

    fn run(&self, act: impl FnOnce()) {
        if self.0.set(()).is_ok() {
            act();
        }
    }
}

// ── Landing ──────────────────────────────────────────────────────────────────

#[tokio::test]
async fn a_save_lands_whole_and_the_next_one_goes_over_it() {
    for in_one_step in [true, false] {
        let server = InMemoryVolume::new("Server");
        let rig = Rig::on(match in_one_step {
            true => server.with_atomic_replace_rename(),
            false => server,
        })
        .await;
        let landed = landed_as(rig.run(rig.save().await, quiet).await);
        rig.assert_only(NEW).await;
        assert_eq!(landed.look, rig.look().await, "the look is the landed file's");
        assert_eq!(&*landed.path, file());
        assert!(!landed.owner_changed && !landed.mode_changed);

        let again = SaveBack {
            snapshot: rig.snapshot(b"once more"),
            over: landed.look,
            ..rig.save().await
        };
        landed_as(rig.run(again, quiet).await);
        rig.assert_only(b"once more").await;
    }
}

/// The snapshot is 0600 and dated by this machine. Neither is the server file's.
#[cfg(unix)]
#[tokio::test]
async fn the_servers_mode_lands_and_never_the_snapshots() {
    use std::os::unix::fs::PermissionsExt as _;
    for mode in [0o664, 0o644, 0o755, 0o600, 0o666] {
        let rig = Rig::new().await;
        rig.mode(mode).await;
        let save = rig.save().await;
        std::fs::set_permissions(&save.snapshot, std::fs::Permissions::from_mode(0o600)).expect("chmod");

        let landed = landed_as(rig.run(save, quiet).await);

        let now = rig.server.read_attributes(file()).await.expect("reads");
        assert_eq!(now.mode, Some(mode), "{mode:o}, whatever this machine's umask is");
        assert!(!landed.mode_changed, "{mode:o}");
    }
}

/// No copy Cmdr makes carries setuid, so the save says the file lost it.
#[tokio::test]
async fn a_setuid_file_loses_the_bit_and_the_save_says_so() {
    let rig = Rig::new().await;
    rig.mode(0o4755).await;
    let landed = landed_as(rig.run(rig.save().await, quiet).await);
    let now = rig.server.read_attributes(file()).await.expect("reads");
    assert_eq!(now.mode, Some(0o755));
    assert!(landed.mode_changed);
}

#[tokio::test]
async fn a_file_that_changes_hands_says_so() {
    let rig = Rig::new().await;
    rig.server.set_owner(file(), OwnerIds { user: 33, group: 33 });
    let landed = landed_as(rig.run(rig.save().await, quiet).await);
    assert!(landed.owner_changed);
}

#[tokio::test]
async fn its_progress_goes_from_bytes_to_finishing() {
    let rig = Rig::new().await;
    let heard = Arc::new(Mutex::new(Vec::new()));
    let hears = Arc::clone(&heard);
    landed_as(
        rig.run(rig.save().await, move |said| hears.lock_ignore_poison().push(said))
            .await,
    );
    let heard = heard.lock_ignore_poison().clone();
    let total = NEW.len() as u64;
    assert_eq!(heard.first(), Some(&SaveProgress::Uploading { done: 0, total }));
    assert_eq!(heard.last(), Some(&SaveProgress::Finishing));
    assert!(!heard.contains(&SaveProgress::WaitingForServer));
}

/// ❗ Under its own name from the first byte: a temp's landing would be a copy there.
#[tokio::test]
async fn a_store_takes_the_save_in_one_step_with_what_the_file_wears() {
    let rig = Rig::on_a_store().await;
    rig.mode(0o640).await;
    let landed = landed_as(rig.run(rig.save().await, quiet).await);
    rig.assert_only(NEW).await;
    assert_eq!(landed.look, rig.look().await);
    let now = rig.server.read_attributes(file()).await.expect("reads");
    assert_eq!(now.mode, Some(0o640));

    let beside = rig.engine.save_beside(
        server_id(),
        file().to_owned(),
        None,
        None,
        rig.snapshot(b"mine"),
        Arc::new(quiet),
    );
    let landed = landed_as(ended(beside).await);
    assert_eq!(&*landed.path, app_path!("/etc/site (my edit).conf"));
    assert_eq!(names(&rig.server).await, ["site (my edit).conf", "site.conf"]);
}

/// A WebDAV server may make a file's ETag from its path, so the temp's isn't the landed file's.
#[tokio::test]
async fn a_version_that_follows_the_path_isnt_taken_for_somebody_elses_save() {
    let server = InMemoryVolume::new("Server").with_version_tags(TaggedBy::WriteAndPath);
    let rig = Rig::on(server).await;
    let landed = landed_as(rig.run(rig.save().await, quiet).await);
    assert_eq!(landed.look, rig.look().await);

    // And one of theirs, of our size, in the same second, still is.
    let date = rig.server.get_metadata(file()).await.expect("there").modified_at;
    let theirs = vec![b'x'; NEW.len()];
    rig.server
        .replace_file_from_outside(file(), theirs, date.expect("dated"));
    let again = SaveBack {
        over: landed.look,
        ..rig.save().await
    };
    let outcome = rig.run(again, quiet).await;
    assert!(matches!(outcome, SaveOutcome::OriginalChanged { .. }), "{outcome:?}");
}

/// The server lets this account give a file away: it stays whose it was.
#[tokio::test]
async fn a_file_stays_its_owners_where_the_server_lets_it() {
    let rig = Rig::on(InMemoryVolume::new("Server").with_owner_writes()).await;
    let owner = OwnerIds { user: 33, group: 34 };
    rig.server.set_owner(file(), owner);
    let landed = landed_as(rig.run(rig.save().await, quiet).await);
    assert!(!landed.owner_changed);
    let now = rig.server.read_attributes(file()).await.expect("reads");
    assert_eq!(now.owner, Some(owner));
}

// ── Changed meanwhile ────────────────────────────────────────────────────────

/// Somebody saves the file before the upload, during it, and right before the swap.
#[tokio::test]
async fn a_file_somebody_else_saved_stays_at_every_step() {
    for kind in ["one step", "through an aside", "a store"] {
        for moment in ["before", "uploading", "finishing"] {
            let label = format!("{moment}, {kind}");
            let rig = match kind {
                "one step" => Rig::on(InMemoryVolume::new("Server").with_atomic_replace_rename()).await,
                "a store" => Rig::on_a_store().await,
                _ => Rig::new().await,
            };
            let save = rig.save().await;
            let (outside, once) = (Arc::clone(&rig.server), Once::new());
            let theirs = move || outside.replace_file_from_outside(file(), THEIRS.to_vec(), 7);
            if moment == "before" {
                theirs();
                once.run(|| {});
            }
            let moment_of = moment.to_owned();
            let theirs = Arc::new(theirs);
            let outcome = rig
                .run(save, move |said| {
                    let due = match said {
                        SaveProgress::Uploading { .. } => moment_of == "uploading",
                        SaveProgress::Finishing => moment_of == "finishing",
                        SaveProgress::WaitingForServer => false,
                    };
                    if due {
                        once.run(|| theirs());
                    }
                })
                .await;

            let SaveOutcome::OriginalChanged { now: Some(now) } = outcome else {
                panic!("{label}: {outcome:?}");
            };
            assert_eq!(now, rig.look().await, "{label}: the look of what's there");
            assert_eq!(now.size(), Some(THEIRS.len() as u64), "{label}");
            assert_eq!(now.modified_at(), Some(7), "{label}");
            rig.assert_only(THEIRS).await;

            // Saying yes to THAT file replaces it.
            let over = SaveBack {
                over: now,
                ..rig.save().await
            };
            landed_as(rig.run(over, quiet).await);
            rig.assert_only(NEW).await;
        }
    }
}

#[tokio::test]
async fn a_file_thats_gone_is_refused_and_nothing_appears() {
    let rig = Rig::new().await;
    let save = rig.save().await;
    rig.server.delete(file()).await.expect("deleted");
    let outcome = rig.run(save, quiet).await;
    assert!(
        matches!(outcome, SaveOutcome::Refused(SaveRefusal::Gone)),
        "{outcome:?}"
    );
    assert_eq!(names(&rig.server).await, Vec::<String>::new());
}

/// It goes while the new version uploads.
#[tokio::test]
async fn a_file_that_goes_during_the_upload_isnt_brought_back() {
    let rig = Rig::new().await;
    let (server, runtime, once) = (Arc::clone(&rig.server), tokio::runtime::Handle::current(), Once::new());
    let outcome = rig
        .run(rig.save().await, move |said| {
            if said == SaveProgress::Finishing {
                once.run(|| {
                    let (server, runtime) = (Arc::clone(&server), runtime.clone());
                    std::thread::spawn(move || runtime.block_on(server.delete(file())).expect("deleted"))
                        .join()
                        .expect("ran");
                });
            }
        })
        .await;
    assert!(
        matches!(outcome, SaveOutcome::Refused(SaveRefusal::Gone)),
        "{outcome:?}"
    );
    assert_eq!(names(&rig.server).await, Vec::<String>::new(), "no temp left");
}

// ── Refusals ─────────────────────────────────────────────────────────────────

#[tokio::test]
async fn each_refusal_is_typed_and_leaves_the_file_alone() {
    // A folder took its name.
    let rig = Rig::new().await;
    let save = rig.save().await;
    rig.server.set_reported_type(file(), true);
    let outcome = rig.run(save, quiet).await;
    assert!(
        matches!(outcome, SaveOutcome::Refused(SaveRefusal::NotAFile)),
        "{outcome:?}"
    );

    // The snapshot is gone.
    let rig = Rig::new().await;
    let save = SaveBack {
        snapshot: rig.dir.join("nowhere"),
        ..rig.save().await
    };
    let outcome = rig.run(save, quiet).await;
    assert!(
        matches!(outcome, SaveOutcome::Refused(SaveRefusal::SnapshotUnreadable)),
        "{outcome:?}"
    );
    rig.assert_only(OLD).await;

    // The server's folder takes no renames from this account.
    let refusal = VolumeError::PermissionDenied {
        path: FILE.to_owned(),
        raw_os_error: None,
    };
    let rig = Rig::on(InMemoryVolume::new("Server").with_rename_failing(refusal)).await;
    let outcome = rig.run(rig.save().await, quiet).await;
    assert!(
        matches!(outcome, SaveOutcome::Refused(SaveRefusal::NoPermission)),
        "{outcome:?}"
    );
    rig.assert_only(OLD).await;

    // A server that only says "no", and is full.
    let refusal = VolumeError::IoError {
        message: "failure".to_owned().into(),
        raw_os_error: None,
    };
    let full = InMemoryVolume::new("Server").with_rename_failing(refusal.clone());
    let rig = Rig::on(full.with_space_info(1_000, 3)).await;
    let outcome = rig.run(rig.save().await, quiet).await;
    assert!(
        matches!(outcome, SaveOutcome::Refused(SaveRefusal::NoRoom)),
        "{outcome:?}"
    );
    rig.assert_only(OLD).await;

    // The same word from one with room to spare.
    let roomy = InMemoryVolume::new("Server").with_rename_failing(refusal);
    let rig = Rig::on(roomy.with_space_info(1_000_000, 900_000)).await;
    let outcome = rig.run(rig.save().await, quiet).await;
    assert!(
        matches!(outcome, SaveOutcome::Refused(SaveRefusal::Other(_))),
        "{outcome:?}"
    );
    rig.assert_only(OLD).await;
}

/// A server where nobody can say where a link leads: the link stays a link.
#[tokio::test]
async fn a_link_is_never_replaced_by_a_file() {
    let rig = Rig::on(InMemoryVolume::new("Server").with_links()).await;
    let link = app_path!("/etc/enabled.conf");
    rig.server
        .create_symlink(link, Path::new("site.conf"))
        .await
        .expect("link");
    let save = SaveBack {
        path: link.to_owned(),
        ..rig.save().await
    };
    let outcome = rig.run(save, quiet).await;
    assert!(
        matches!(outcome, SaveOutcome::Refused(SaveRefusal::LinkOutOfReach)),
        "{outcome:?}"
    );
    assert_eq!(rig.server.entry_kind(link).await.expect("there"), EntryKind::Symlink);
    assert_eq!(read(&rig.server, file()).await.as_deref(), Some(OLD));
}

#[tokio::test]
async fn an_unknown_volume_is_a_server_thats_away() {
    let rig = Rig::new().await;
    let save = SaveBack {
        volume_id: test_volume_id("elsewhere"),
        ..rig.save().await
    };
    let outcome = rig.run(save, quiet).await;
    assert!(matches!(outcome, SaveOutcome::ServerAway), "{outcome:?}");
}

/// A server that gives every new file 0644 and changes nobody's mode.
struct NoChmod {
    inner: Arc<InMemoryVolume>,
}

crate::forward_volume_methods!(impl Volume for NoChmod, inner => every_other_method {
    fn as_any(&self) -> &dyn std::any::Any {
        self
    }
    fn read_attributes<'a>(
        &'a self,
        path: &'a AppPath,
    ) -> Pin<Box<dyn Future<Output = Result<AttributeState, VolumeError>> + Send + 'a>> {
        Box::pin(async move {
            let read = self.inner.read_attributes(path).await?;
            let mode = if path == file() { read.mode } else { Some(0o644) };
            Ok(AttributeState { mode, ..read })
        })
    }
    fn write_attributes<'a>(
        &'a self,
        path: &'a AppPath,
        _target: &'a AttributeState,
    ) -> Pin<Box<dyn Future<Output = Result<AttributeState, AttributeWriteError>> + Send + 'a>> {
        Box::pin(async move {
            Err(AttributeWriteError::untouched(AttributeRefusal::Volume(VolumeError::PermissionDenied {
                path: path.wire().into_owned(),
                raw_os_error: None,
            })))
        })
    }
});

/// A private file whose replacement can't be made private is never put there for all to read. One
/// that only loses rights lands, and the save says so.
#[tokio::test]
async fn a_private_file_never_lands_readable() {
    for (mode, lands) in [(0o600, false), (0o664, true)] {
        let rig = Rig::new().await;
        rig.mode(mode).await;
        let server = NoChmod {
            inner: Arc::clone(&rig.server),
        };
        rig.engine.volumes().register(&server_id(), Arc::new(server));
        let outcome = rig.run(rig.save().await, quiet).await;
        if lands {
            assert!(landed_as(outcome).mode_changed);
            rig.assert_only(NEW).await;
        } else {
            assert!(
                matches!(outcome, SaveOutcome::Refused(SaveRefusal::NoPermission)),
                "{outcome:?}"
            );
            rig.assert_only(OLD).await;
        }
    }
}

// ── Cancel ───────────────────────────────────────────────────────────────────

/// A cancel during the upload, and with every byte there right before the landing.
#[tokio::test]
async fn a_cancel_before_the_landing_leaves_the_server_as_it_was() {
    for finishing in [false, true] {
        let rig = Rig::new().await;
        let engine: crate::Operations = rig.engine.clone();
        let once = Once::new();
        let outcome = rig
            .run(rig.save().await, move |said| {
                if matches!(said, SaveProgress::Finishing) == finishing {
                    once.run(|| {
                        for row in engine.list_operations() {
                            engine.cancel_operation(&OperationId::from_wire(row.operation_id));
                        }
                    });
                }
            })
            .await;
        assert!(matches!(outcome, SaveOutcome::Canceled), "{finishing}: {outcome:?}");
        rig.assert_only(OLD).await;
        assert!(rig.engine.list_operations().is_empty());
    }
}

/// One held back by an eject never ran.
#[tokio::test]
async fn a_cancel_before_it_starts_says_canceled() {
    let rig = Rig::new().await;
    rig.engine.volumes().set_ejecting(&server_id(), true);
    let save = rig.engine.save_back(rig.save().await, Arc::new(quiet));
    assert_eq!(rig.engine.list_operations()[0].status, LifecycleStatus::Queued);
    rig.engine.cancel_operation(&save.operation_id);
    assert!(matches!(ended(save).await, SaveOutcome::Canceled));
    rig.assert_only(OLD).await;
}

/// The quit's last word: the save is let go where it stands, and nobody claims an outcome.
#[tokio::test]
async fn a_quit_that_stops_waiting_hears_no_outcome() {
    let rig = Rig::new().await;
    let engine: crate::Operations = rig.engine.clone();
    let save = rig.engine.save_back(
        rig.save().await,
        Arc::new(move |said| {
            if matches!(said, SaveProgress::Uploading { .. }) {
                engine.registry().abort_all();
            }
        }),
    );
    // Either it wound down as a cancel, or it was let go: never "landed".
    let outcome = tokio::time::timeout(WAIT, save.ended()).await.expect("ends");
    assert!(matches!(outcome, None | Some(SaveOutcome::Canceled)), "{outcome:?}");
    assert_eq!(read(&rig.server, file()).await.as_deref(), Some(OLD));
}

// ── The queue ────────────────────────────────────────────────────────────────

/// A big copy holds the server's lane for as long as it runs. A save doesn't wait for it.
#[tokio::test]
async fn a_save_never_waits_behind_a_transfer_to_the_same_server() {
    let rig = Rig::new().await;
    let transfer = cmdr_operation_log::new_operation_id();
    let descriptor = OperationDescriptor {
        operation_id: transfer.clone(),
        operation_type: WriteOperationType::Copy,
        lanes: vec![rig.server.lane_key()],
        volume_ids: vec![server_id()],
        summary: OperationSummaryText::default(),
        footprint: Footprint::nothing(),
        rollback_support: RollbackSupport::Supported,
        preview_id: None,
        reverses: None,
    };
    let forever =
        |_: crate::Operations| -> Pin<Box<dyn Future<Output = ()> + Send>> { Box::pin(std::future::pending()) };
    rig.engine
        .manager()
        .spawn_managed(descriptor, rig.engine.new_state(), Box::new(forever));

    landed_as(rig.run(rig.save().await, quiet).await);

    assert_eq!(
        rig.engine.manager().lifecycle_status(&transfer),
        Some(LifecycleStatus::Running),
        "the transfer still holds the lane"
    );
}

/// Two saves of one file take turns, so the second meets the file the first left.
#[tokio::test]
async fn two_saves_of_one_file_take_turns() {
    let rig = Rig::new().await;
    let busy = Arc::new(Mutex::new(Vec::new()));
    let (rows, engine): (_, crate::Operations) = (Arc::clone(&busy), rig.engine.clone());
    let first = rig.save().await;
    let second = first.clone();
    let first = rig.engine.save_back(
        first,
        Arc::new(move |_| rows.lock_ignore_poison().push(engine.list_operations())),
    );
    let second = rig.engine.save_back(second, Arc::new(quiet));
    landed_as(ended(first).await);
    let outcome = ended(second).await;
    assert!(
        matches!(outcome, SaveOutcome::OriginalChanged { .. }),
        "it was made from the file before the first save: {outcome:?}"
    );
    for rows in busy.lock_ignore_poison().iter() {
        let running = rows.iter().filter(|row| row.status == LifecycleStatus::Running).count();
        assert_eq!(running, 1, "never both at once");
    }
}

/// ❗ "Start now" skips the lane that keeps two saves of one file apart, so it's refused here,
/// whatever a person says, and the second save still gets its turn.
#[tokio::test]
async fn a_second_save_of_one_file_never_starts_beside_the_first() {
    use crate::manager::StartNowOutcome;
    let rig = Rig::new().await;
    let answers = Arc::new(Mutex::new(Vec::new()));
    let (said, engine): (_, crate::Operations) = (Arc::clone(&answers), rig.engine.clone());
    let first = rig.save().await;
    let second = first.clone();
    let first = rig.engine.save_back(
        first,
        Arc::new(move |_| {
            let rows = engine.list_operations();
            for row in rows.iter().filter(|row| row.status == LifecycleStatus::Queued) {
                let id = OperationId::from_wire(&row.operation_id);
                for confirmed in [false, true] {
                    let answer = engine.start_queued_operation_now(&id, confirmed);
                    said.lock_ignore_poison().push(answer);
                }
            }
        }),
    );
    let second = rig.engine.save_back(second, Arc::new(quiet));
    landed_as(ended(first).await);
    assert!(matches!(ended(second).await, SaveOutcome::OriginalChanged { .. }));
    let answers = answers.lock_ignore_poison();
    assert!(!answers.is_empty(), "the second one waited while the first ran");
    assert!(
        answers.iter().all(|said| *said == StartNowOutcome::RewritesSameFile),
        "{answers:?}"
    );
}

/// The file's volume counts as busy while it's written to, so nobody ejects it.
#[tokio::test]
async fn the_server_is_busy_while_a_save_runs() {
    let rig = Rig::new().await;
    let engine: crate::Operations = rig.engine.clone();
    let busy = Arc::new(Mutex::new(false));
    let seen = Arc::clone(&busy);
    landed_as(
        rig.run(rig.save().await, move |_| {
            *seen.lock_ignore_poison() |= engine.operations_need_volume(&server_id());
        })
        .await,
    );
    assert!(*busy.lock_ignore_poison());
    assert!(!rig.engine.operations_need_volume(&server_id()));
}

// ── The journal ──────────────────────────────────────────────────────────────

/// So a server that drops meanwhile and comes back as another one never gets the edit (#2582).
/// `network_cells/smb_same_share_test.rs` in the app plays it on a share.
#[tokio::test]
async fn a_save_holds_the_server_to_its_place_until_it_ends() {
    let rig = Rig::new().await;
    let held = Arc::new(Mutex::new(Vec::new()));
    let watch = |rig: &Rig| -> SaveProgressObserver {
        let (server, held) = (Arc::clone(&rig.server), Arc::clone(&held));
        Arc::new(move |_| held.lock_ignore_poison().push(server.live_same_place_holds()))
    };
    let over = rig.engine.save_back(rig.save().await, watch(&rig));
    landed_as(ended(over).await);
    let beside = rig.engine.save_beside(
        server_id(),
        file().to_owned(),
        None,
        None,
        rig.snapshot(NEW),
        watch(&rig),
    );
    landed_as(ended(beside).await);
    let held = held.lock_ignore_poison().clone();
    assert!(!held.is_empty() && held.iter().all(|holds| *holds == 1), "{held:?}");
    assert_eq!(rig.server.live_same_place_holds(), 0);
}

#[tokio::test]
async fn a_session_has_one_entry_however_many_saves_land() {
    let rig = Rig::journaled().await;
    let session = cmdr_operation_log::new_operation_id();
    let entry = EditEntry {
        op_id: session.clone(),
        initiator: Initiator::User,
        original: EditOriginal::Kept,
        puts_original_back: false,
    };
    let mut over = rig.look().await;
    for (bytes, recorded) in [
        (NEW, EditRecorded::Created),
        (b"a second save".as_slice(), EditRecorded::Refreshed),
    ] {
        let save = SaveBack {
            over,
            snapshot: rig.snapshot(bytes),
            entry: Some(entry.clone()),
            ..rig.save().await
        };
        let landed = landed_as(rig.run(save, quiet).await);
        assert_eq!(landed.entry, Some(recorded));
        over = landed.look;
    }
    let row = rig.entry(&session).expect("journaled");
    assert_eq!(row.kind, OpKind::Edit);
    assert_eq!(row.rollback_state, RollbackState::Rollbackable);
    assert_eq!(row.bytes_total, 13);
    assert_eq!(row.source_volume_id, Some(server_id()));
    let conn = open_read_connection(rig.db()).expect("read");
    let count: i64 = conn
        .query_row("SELECT COUNT(*) FROM operations", [], |row| row.get(0))
        .expect("count");
    assert_eq!(count, 1, "an upload journals nothing of its own");
}

#[tokio::test]
async fn a_save_that_doesnt_land_journals_nothing() {
    let rig = Rig::journaled().await;
    let session = cmdr_operation_log::new_operation_id();
    let save = SaveBack {
        entry: Some(EditEntry {
            op_id: session.clone(),
            initiator: Initiator::User,
            original: EditOriginal::Kept,
            puts_original_back: false,
        }),
        ..rig.save().await
    };
    rig.server.replace_file_from_outside(file(), THEIRS.to_vec(), 7);
    rig.run(save, quiet).await;
    assert!(rig.entry(&session).is_none());
}

// ── Beside it ────────────────────────────────────────────────────────────────

#[tokio::test]
async fn a_copy_of_the_edit_takes_the_next_free_name() {
    let rig = Rig::new().await;
    rig.mode(0o640).await;
    let mut taken = vec!["site.conf".to_owned()];
    for name in ["site (my edit).conf", "site (my edit 2).conf", "site (my edit 3).conf"] {
        let snapshot = rig.snapshot(name.as_bytes());
        let landed = landed_as(
            ended(
                rig.engine
                    .save_beside(server_id(), file().to_owned(), None, None, snapshot, Arc::new(quiet)),
            )
            .await,
        );
        let at = app_path_buf(&format!("/etc/{name}"));
        assert_eq!(landed.path, at);
        assert!(!landed.owner_changed && landed.entry.is_none());
        assert_eq!(read(&rig.server, &at).await.as_deref(), Some(name.as_bytes()));
        let wears = rig.server.read_attributes(&at).await.expect("reads");
        assert_eq!(wears.mode, Some(0o640), "the edited file's");
        taken.push(name.to_owned());
        taken.sort();
        assert_eq!(names(&rig.server).await, taken, "no temp");
    }
    assert_eq!(read(&rig.server, file()).await.as_deref(), Some(OLD));
}

/// The name is taken while the copy uploads: it's theirs, and the copy goes on to the next.
#[tokio::test]
async fn a_copy_never_replaces_a_name_taken_meanwhile() {
    let rig = Rig::new().await;
    let (server, runtime, once) = (Arc::clone(&rig.server), tokio::runtime::Handle::current(), Once::new());
    let theirs = app_path!("/etc/site (my edit).conf");
    let snapshot = rig.snapshot(NEW);
    let taking = move |said| {
        if said == SaveProgress::Finishing {
            once.run(|| {
                let (server, runtime) = (Arc::clone(&server), runtime.clone());
                std::thread::spawn(move || runtime.block_on(server.create_file(theirs, THEIRS)).expect("made"))
                    .join()
                    .expect("ran");
            });
        }
    };
    let landed = landed_as(
        ended(
            rig.engine
                .save_beside(server_id(), file().to_owned(), None, None, snapshot, Arc::new(taking)),
        )
        .await,
    );
    assert_eq!(landed.path, app_path_buf("/etc/site (my edit 2).conf"));
    assert_eq!(read(&rig.server, theirs).await.as_deref(), Some(THEIRS));
    assert_eq!(read(&rig.server, &landed.path).await.as_deref(), Some(NEW));
}

/// "Save mine as a copy" is what's left when the file itself is gone.
#[tokio::test]
async fn a_copy_lands_even_with_the_edited_file_gone() {
    let rig = Rig::new().await;
    rig.server.delete(file()).await.expect("deleted");
    let snapshot = rig.snapshot(NEW);
    landed_as(
        ended(
            rig.engine
                .save_beside(server_id(), file().to_owned(), None, None, snapshot, Arc::new(quiet)),
        )
        .await,
    );
    assert_eq!(names(&rig.server).await, ["site (my edit).conf"]);
}

/// ❗ The person may have opened a file only they could read, and a new one gets the server's default,
/// which others read. So it's what the file was when it was opened, less what only its group had:
/// nobody can say any more which group that was. And with nothing known, it's theirs alone.
#[tokio::test]
async fn a_copy_of_a_file_thats_gone_is_no_more_open_than_it_was() {
    for (known, lands) in [
        (Some(0o600), 0o600),
        (Some(0o640), 0o600),
        (Some(0o664), 0o644),
        (Some(0o755), 0o755),
        (None, 0o600),
    ] {
        let rig = Rig::new().await;
        let was = rig.look().await.wearing(known);
        rig.server.delete(file()).await.expect("deleted");
        let beside = rig.engine.save_beside(
            server_id(),
            file().to_owned(),
            Some(was),
            None,
            rig.snapshot(NEW),
            Arc::new(quiet),
        );
        let landed = landed_as(ended(beside).await);
        let wears = rig.server.read_attributes(&landed.path).await.expect("reads");
        assert_eq!(wears.mode, Some(lands), "{known:?}");
        assert!(!landed.mode_changed && !landed.owner_changed);
    }
}

/// The mode a save left is what a later copy goes by, and it's no part of telling versions apart.
#[tokio::test]
async fn a_landed_saves_look_knows_its_mode() {
    let rig = Rig::new().await;
    rig.mode(0o755).await;
    let landed = landed_as(rig.run(rig.save().await, quiet).await);
    assert_eq!(landed.look, rig.look().await, "whatever it wears");
    rig.server.delete(file()).await.expect("deleted");
    let beside = rig.engine.save_beside(
        server_id(),
        file().to_owned(),
        Some(landed.look),
        None,
        rig.snapshot(NEW),
        Arc::new(quiet),
    );
    let copy = landed_as(ended(beside).await);
    let wears = rig.server.read_attributes(&copy.path).await.expect("reads");
    assert_eq!(wears.mode, Some(0o755));
}

#[test]
fn the_mark_goes_before_the_extension() {
    let named = |path: &str, attempt| my_edit_beside(&app_path_buf(path), attempt).map(|p| p.wire().into_owned());
    assert_eq!(named("/a/site.conf", 1).as_deref(), Some("/a/site (my edit).conf"));
    assert_eq!(named("/a/site.conf", 2).as_deref(), Some("/a/site (my edit 2).conf"));
    assert_eq!(named("/a/Makefile", 1).as_deref(), Some("/a/Makefile (my edit)"));
    assert_eq!(named("/a/.bashrc", 1).as_deref(), Some("/a/.bashrc (my edit)"));
    assert_eq!(named("/a/b.tar.gz", 3).as_deref(), Some("/a/b.tar (my edit 3).gz"));
}

/// On a share the staged file gets the access of the very file it replaces, and what the share says
/// of it reaches the save.
#[tokio::test]
async fn a_shares_word_on_access_reaches_the_save() {
    for (access, unsure) in [(SavedAccess::Unsure, true), (SavedAccess::Kept, false)] {
        let rig = Rig::on(InMemoryVolume::new("Share").with_access(access)).await;
        let landed = landed_as(rig.run(rig.save().await, quiet).await);
        assert_eq!(landed.unsure.access, unsure);
        assert!(!landed.unsure.tags);
        let gave = rig.server.gave_access();
        assert!(matches!(&gave[..], [(_, of)] if &**of == file()), "{gave:?}");
    }
}

/// ❗ Refused over the file, and still not a dead end: the copy beside it, which the refusal offers,
/// lands and says to look.
#[tokio::test]
async fn a_share_that_would_open_the_file_up_takes_only_the_copy_beside_it() {
    let rig = Rig::on(InMemoryVolume::new("Share").with_access(SavedAccess::WouldChange)).await;
    let outcome = rig.run(rig.save().await, quiet).await;
    assert!(
        matches!(outcome, SaveOutcome::Refused(SaveRefusal::AccessWouldChange)),
        "{outcome:?}"
    );
    rig.assert_only(OLD).await;

    let landed = landed_as(ended(rig.beside(NEW)).await);
    assert!(landed.unsure.access);
    assert_eq!(&*landed.path, app_path!("/etc/site (my edit).conf"), "the first name");
    assert_eq!(names(&rig.server).await, ["site (my edit).conf", "site.conf"]);
}

/// Somebody changed who may open the file while the new one went up. ❗ What the share says at the end
/// counts, and nothing takes the old file's place before that.
#[tokio::test]
async fn access_changed_during_the_upload_is_asked_about_before_the_swap() {
    let share = |later| {
        InMemoryVolume::new("Share")
            .with_access(SavedAccess::Kept)
            .with_access_changed_meanwhile(later)
    };
    let rig = Rig::on(share(SavedAccess::WouldChange)).await;
    let outcome = rig.run(rig.save().await, quiet).await;
    assert!(
        matches!(outcome, SaveOutcome::Refused(SaveRefusal::AccessWouldChange)),
        "{outcome:?}"
    );
    rig.assert_only(OLD).await;
    let landed = landed_as(ended(rig.beside(NEW)).await);
    assert!(landed.unsure.access, "the copy lands and says to look");
    assert_eq!(names(&rig.server).await, ["site (my edit).conf", "site.conf"]);

    let rig = Rig::on(share(SavedAccess::Unsure)).await;
    let landed = landed_as(rig.run(rig.save().await, quiet).await);
    assert!(landed.unsure.access);
}

#[tokio::test]
async fn a_copy_beside_a_file_on_a_share_gets_its_access() {
    let rig = Rig::on(InMemoryVolume::new("Share").with_access(SavedAccess::Kept)).await;
    let landed = landed_as(ended(rig.beside(NEW)).await);
    assert!(!landed.unsure.any());
    let gave = rig.server.gave_access();
    assert!(matches!(&gave[..], [(_, of)] if &**of == file()), "{gave:?}");
}

#[tokio::test]
async fn an_object_stores_word_on_access_reaches_the_save() {
    let rig = Rig::on(a_store().with_access(SavedAccess::Unsure)).await;
    let landed = landed_as(rig.run(rig.save().await, quiet).await);
    assert!(landed.unsure.access && !landed.unsure.tags);

    let rig = Rig::on(a_store().with_access(SavedAccess::WouldChange)).await;
    let outcome = rig.run(rig.save().await, quiet).await;
    assert!(
        matches!(outcome, SaveOutcome::Refused(SaveRefusal::AccessWouldChange)),
        "{outcome:?}"
    );
    rig.assert_only(OLD).await;
    let beside = rig.engine.save_beside(
        server_id(),
        file().to_owned(),
        None,
        None,
        rig.snapshot(NEW),
        Arc::new(quiet),
    );
    let landed = landed_as(ended(beside).await);
    assert!(landed.unsure.access, "it isn't open to whoever the old file is");
}

/// An object store that takes the first upload without a word, and then says nothing but "no".
struct WordlessStore {
    inner: Arc<InMemoryVolume>,
    took_one: std::sync::atomic::AtomicBool,
}

crate::forward_volume_methods!(impl Volume for WordlessStore, inner => every_other_method {
    fn as_any(&self) -> &dyn std::any::Any {
        self
    }
    fn publish_whole<'a>(
        &'a self,
        path: &'a AppPath,
        onto: cmdr_fs::volume::PublishOnto<'a>,
        length: cmdr_fs::volume::StreamLength,
        stream: Box<dyn cmdr_fs::volume::VolumeReadStream>,
        on_progress: &'a (dyn Fn(cmdr_fs::volume::StreamWriteProgress) -> std::ops::ControlFlow<()> + Sync),
    ) -> Pin<Box<dyn Future<Output = Result<cmdr_fs::volume::PublishedFile, cmdr_fs::volume::NotPublished>> + Send + 'a>> {
        Box::pin(async move {
            if self.took_one.swap(true, std::sync::atomic::Ordering::Relaxed) {
                return Err(VolumeError::IoError { message: "HTTP 500".to_owned().into(), raw_os_error: None }.into());
            }
            self.inner.publish_whole(path, onto, length, stream, on_progress).await?;
            Err(VolumeError::ConnectionTimeout("no answer".into()).into())
        })
    }
});

/// ❗ "Refused" would say the edit isn't there. It is.
#[tokio::test]
async fn an_upload_that_may_have_landed_is_never_refused_for_want_of_an_answer() {
    let rig = Rig::on(a_store().with_backend_kind(BackendKind::S3)).await;
    let store = WordlessStore {
        inner: Arc::clone(&rig.server),
        took_one: std::sync::atomic::AtomicBool::new(false),
    };
    let save = rig.save().await;
    rig.engine.volumes().register(&server_id(), Arc::new(store));
    let outcome = rig.run(save, quiet).await;
    rig.assert_only(NEW).await;
    assert!(matches!(outcome, SaveOutcome::ServerAway), "{outcome:?}");
}

#[path = "save_back/access_tests.rs"]
mod access;
#[path = "save_back/dropped_tests.rs"]
mod dropped;
#[path = "save_back/slipped_in_tests.rs"]
mod slipped_in;
