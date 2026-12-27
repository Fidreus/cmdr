//! A file edited in the person's own app, saved back to a live server or phone: the scenarios
//! every place that opens files by working copy (`Volume::opens_by_working_copy`) has to pass,
//! written once against `dyn Volume`.
//!
//! The outcomes themselves, step by step, are the engine's own cells (`src/save_back_tests.rs`);
//! these ask what only the real backend can say.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use cmdr_fs::app_path::AppPathBuf;
use cmdr_fs::metadata::AttributeState;
use cmdr_fs::testing::TestDir;
use cmdr_fs::volume::{StreamLength, Volume, VolumeId, WriteMode};
use cmdr_operation_log::types::{Initiator, OperationId};
use cmdr_operation_log::writer::EditOriginal;
use cmdr_operations::testing::TestOperationLog;
use cmdr_operations::{EditEntry, Operations, OriginalLook, SaveBack, SaveLanded, SaveOutcome, SaveProgress};

use super::network_transfer_test_support::{clean_deep, place_on, read_all, self_describing_bytes};
use super::smb_test_support::inline_read_stream;
use super::suite_host;

/// Past one upload chunk on every backend.
pub(super) const EDIT_BYTES: usize = 600_000;

/// Big enough that a cancel lands in the middle.
pub(super) const LONG_EDIT_BYTES: usize = 24 * 1024 * 1024;

/// The file most scenarios edit.
pub(super) const FILE: &str = "site.conf";

pub(super) const ORIGINAL: &[u8] = b"the version from before the edit";

/// Another version of [`ORIGINAL`]'s size.
const THEIRS_OF_ONE_SIZE: &[u8] = b"THE VERSION FROM BEFORE THE EDIT";

/// How long one save may take before a cell calls it stuck.
const PATIENCE: Duration = Duration::from_secs(180);

/// `site.conf` on the server, open in an editor.
pub(super) struct SaveSession {
    pub(super) engine: Operations,
    /// Kept for the scratch folder its database is in.
    _log: TestOperationLog,
    pub(super) server: Arc<dyn Volume>,
    id: VolumeId,
    dir: PathBuf,
    pub(super) op_id: OperationId,
    pub(super) local: TestDir,
}

impl SaveSession {
    /// Edits `site.conf` in `dir`, an empty folder on `server`, which is registered as `id`.
    pub(super) async fn new(server: Arc<dyn Volume>, id: VolumeId, dir: PathBuf, what: &str) -> Self {
        let log = TestOperationLog::opened(what);
        let engine = suite_host::engine_journaling_into(&log);
        Self::on(engine, log, server, id, dir, what).await
    }

    /// [`Self::new`] on an engine of the cell's own, journaling into `log`.
    pub(super) async fn on(
        engine: Operations,
        log: TestOperationLog,
        server: Arc<dyn Volume>,
        id: VolumeId,
        dir: PathBuf,
        what: &str,
    ) -> Self {
        let session = Self {
            engine,
            _log: log,
            server,
            id,
            dir,
            op_id: cmdr_operation_log::new_operation_id(),
            local: TestDir::new(what),
        };
        session.put(FILE, ORIGINAL).await;
        session
    }

    /// The same file and engine, with the volume that serves the place now: a phone that was
    /// unplugged comes back as a new one.
    #[allow(dead_code, reason = "the app's phone cells are the ones that unplug")]
    pub(super) fn again_on(self, server: Arc<dyn Volume>) -> Self {
        Self { server, ..self }
    }

    /// The same file and folder, edited by whoever `server` is signed in as.
    #[allow(
        dead_code,
        reason = "the app compiles this file for its phone cells, which have no accounts"
    )]
    pub(super) fn served_by(self, server: Arc<dyn Volume>) -> Self {
        suite_host::volumes().register(&self.id, Arc::clone(&server));
        Self { server, ..self }
    }

    pub(super) fn at(&self, name: &str) -> AppPathBuf {
        place_on(&*self.server, &self.dir.join(name))
    }

    pub(super) async fn put(&self, name: &str, bytes: &[u8]) {
        // ❌ Not `create_file`: MTP has none.
        let (at, length) = (self.at(name), StreamLength::Known(bytes.len() as u64));
        let stream = inline_read_stream(bytes.to_vec());
        let go_on = |_| std::ops::ControlFlow::Continue(());
        let put = self
            .server
            .write_from_stream(&at, WriteMode::CreateNew, length, stream, &go_on);
        put.await.expect("seeded");
    }

    pub(super) async fn chmod(&self, name: &str, mode: u32) {
        let now = self.attributes(name).await;
        let to = AttributeState {
            mode: Some(mode),
            ..now
        };
        self.server.write_attributes(&self.at(name), &to).await.expect("chmod");
    }

    pub(super) async fn attributes(&self, name: &str) -> AttributeState {
        self.server.read_attributes(&self.at(name)).await.expect("reads")
    }

    pub(super) async fn look(&self, name: &str) -> OriginalLook {
        OriginalLook::of(&self.server.fresh_metadata(&self.at(name)).await.expect("there"))
    }

    fn snapshot(&self, bytes: &[u8]) -> PathBuf {
        let path = self.local.join(cmdr_operation_log::new_operation_id().to_string());
        std::fs::write(&path, bytes).expect("snapshot");
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt as _;
            std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600)).expect("private");
        }
        path
    }

    pub(super) fn a_save(&self, name: &str, bytes: &[u8], over: OriginalLook) -> SaveBack {
        SaveBack {
            volume_id: self.id.clone(),
            path: self.at(name),
            snapshot: self.snapshot(bytes),
            over,
            place: None,
            entry: Some(EditEntry {
                op_id: self.op_id.clone(),
                initiator: Initiator::User,
                original: EditOriginal::Kept,
                puts_original_back: false,
            }),
        }
    }

    pub(super) async fn save(&self, name: &str, bytes: &[u8], over: OriginalLook) -> SaveOutcome {
        self.run(self.a_save(name, bytes, over), |_, _| {}).await
    }

    /// Runs `save` to its end. `on_progress` hears it, with the engine and the save's own id.
    pub(super) async fn run(
        &self,
        save: SaveBack,
        on_progress: impl Fn(SaveProgress, &dyn Fn()) + Send + Sync + 'static,
    ) -> SaveOutcome {
        let id: Arc<std::sync::OnceLock<OperationId>> = Arc::default();
        let (engine, named) = (self.engine.clone(), Arc::clone(&id));
        let started = self.engine.save_back(
            save,
            Arc::new(move |progress| {
                on_progress(progress, &|| {
                    if let Some(id) = named.get() {
                        engine.cancel_operation(id);
                    }
                });
            }),
        );
        let _ = id.set(started.operation_id.clone()); // it's set nowhere else
        let ended = tokio::time::timeout(PATIENCE, started.ended()).await;
        ended.expect("the save ends").expect("it says how it ended")
    }

    pub(super) async fn save_beside(&self, name: &str, bytes: &[u8]) -> SaveOutcome {
        let started = self.engine.save_beside(
            self.id.clone(),
            self.at(name),
            None,
            None,
            self.snapshot(bytes),
            Arc::new(|_| {}),
        );
        let ended = tokio::time::timeout(PATIENCE, started.ended()).await;
        ended.expect("the save ends").expect("it says how it ended")
    }

    pub(super) async fn read(&self, name: &str) -> Vec<u8> {
        read_all(&*self.server, &self.dir.join(name)).await
    }

    /// The bytes of `name`, a file inside the zip `archive` serves.
    pub(super) async fn read_in(&self, archive: &dyn Volume, name: &str) -> Vec<u8> {
        let mut stream = archive.open_read_stream(&self.at(name)).await.expect("opens");
        let mut bytes = Vec::new();
        while let Some(chunk) = stream.next_chunk().await {
            bytes.extend(chunk.expect("a chunk"));
        }
        bytes
    }

    pub(super) async fn names(&self) -> Vec<String> {
        let dir = place_on(&*self.server, &self.dir);
        let entries = self.server.list_directory(&dir, None).await.expect("lists");
        let mut names: Vec<_> = entries.into_iter().map(|e| e.name.wire().into_owned()).collect();
        names.sort();
        names
    }

    /// Nothing is beside the file, or won't be in a moment: a server may store what arrived of an
    /// upload that was cut off after its delete, and the engine asks for it again.
    pub(super) async fn only_the_file_is_left(&self) {
        let mut names = self.names().await;
        for _ in 0..100 {
            if names == [FILE] {
                return;
            }
            // allowed-test-sleep: the poll's own cadence, over a listing only the server can answer
            tokio::time::sleep(Duration::from_millis(100)).await;
            names = self.names().await;
        }
        panic!("something stayed beside the file: {names:?}");
    }

    pub(super) async fn end(self) {
        clean_deep(&*self.server, Path::new(&self.dir)).await;
    }
}

#[track_caller]
pub(super) fn landed(outcome: SaveOutcome) -> SaveLanded {
    match outcome {
        SaveOutcome::Landed(landed) => landed,
        other => panic!("it didn't land: {other:?}"),
    }
}

/// Two saves in a row land whole, the second over the look the first answered with: at once, and of
/// one size, which a date in whole seconds can't tell apart.
pub(super) async fn saves_land_one_after_another(session: &SaveSession) {
    let edited = self_describing_bytes(EDIT_BYTES, "edited");
    let first = landed(session.save(FILE, &edited, session.look(FILE).await).await);
    assert_eq!(session.read(FILE).await, edited);
    assert_eq!(session.names().await, [FILE], "no temp and no aside");
    assert_eq!(first.look, session.look(FILE).await, "the landed file's own look");
    assert!(!first.mode_changed && !first.owner_changed);

    let again = self_describing_bytes(EDIT_BYTES, "edited again");
    let second = landed(session.save(FILE, &again, first.look).await);
    assert_eq!(session.read(FILE).await, again);
    assert_eq!(session.names().await, [FILE]);
    assert_eq!(second.look, session.look(FILE).await);
    assert!(!second.mode_changed && !second.owner_changed);
}

/// Somebody else's version, saved at once, stays; the edit lands beside it, or over it once the
/// person was shown it. `tells`: the server names versions, or dates finer than a second, so theirs
/// has the same size; elsewhere it has another.
pub(super) async fn a_file_changed_meanwhile_stays(session: &SaveSession, tells: bool) {
    let opened = session.look(FILE).await;
    let theirs: &[u8] = if tells {
        THEIRS_OF_ONE_SIZE
    } else {
        b"somebody else's version"
    };
    session.server.delete(&session.at(FILE)).await.expect("replaced");
    session.put(FILE, theirs).await;

    let outcome = session.save(FILE, b"mine", opened).await;

    let SaveOutcome::OriginalChanged { now: Some(now) } = outcome else {
        panic!("{outcome:?}");
    };
    assert_eq!(now, session.look(FILE).await);
    assert_eq!(session.read(FILE).await, theirs);
    assert_eq!(session.names().await, [FILE], "no temp");

    let beside = "site (my edit).conf";
    let copy = landed(session.save_beside(FILE, b"mine").await);
    assert_eq!(copy.path, session.at(beside));
    assert_eq!(copy.look, session.look(beside).await);
    assert_eq!(session.read(beside).await, b"mine");
    assert_eq!(session.names().await, [beside, FILE]);

    landed(session.save(FILE, b"mine after all", now).await);
    assert_eq!(session.read(FILE).await, b"mine after all");
}

/// A cancel in the middle of the upload leaves the file as it was, and nothing beside it.
pub(super) async fn a_cancel_mid_upload_leaves_the_file_alone(session: &SaveSession) {
    cancels_mid_upload(session).await;
    assert_eq!(session.names().await, [FILE], "the partial upload is gone");
}

/// Canceled with bytes on their way: the server's file is as it was. What's beside it is the caller's.
pub(super) async fn cancels_mid_upload(session: &SaveSession) {
    let opened = session.look(FILE).await;
    let long = self_describing_bytes(LONG_EDIT_BYTES, "a long edit");
    let outcome = session
        .run(session.a_save(FILE, &long, opened), |progress, cancel| {
            if matches!(progress, SaveProgress::Uploading { done, .. } if done > 0) {
                cancel();
            }
        })
        .await;
    assert!(matches!(outcome, SaveOutcome::Canceled), "{outcome:?}");
    assert_eq!(session.read(FILE).await, ORIGINAL);
    assert_eq!(session.look(FILE).await, opened);
}

/// The file edited in [`put_a_zip`]'s zip.
pub(super) const ZIPPED: &str = "site.zip/site/site.conf";

/// The other file in there.
pub(super) const ZIPPED_TOO: &str = "site.zip/other.bin";

/// What [`ZIPPED_TOO`] holds.
pub(super) fn bystander() -> Vec<u8> {
    self_describing_bytes(EDIT_BYTES, "bystander")
}

fn zip_of(edited: &[u8], other: &[u8]) -> Vec<u8> {
    use cmdr_archive::test_fixtures::{build_zip, deflated};
    build_zip(&[
        deflated("site/site.conf", edited.to_vec()),
        deflated("other.bin", other.to_vec()),
    ])
}

/// Puts `site.zip` beside `site.conf`, for [`saves_into_a_zip_land`].
pub(super) async fn put_a_zip(session: &SaveSession) {
    session.put("site.zip", &zip_of(ORIGINAL, &bystander())).await;
}

/// Saves of a file inside the zip change that file alone; a neighbor somebody else changed is kept,
/// and their change to the file itself stays. `archive` serves the zip, as the place's routing does.
pub(super) async fn saves_into_a_zip_land(session: &SaveSession, archive: &dyn Volume) {
    let read = async |name: &str| session.read_in(archive, name).await;
    let look = async || {
        let looked = OriginalLook::at(archive, &session.at(ZIPPED)).await;
        looked.expect("there").0
    };
    // Straight after a listing, which a phone remembers for seconds.
    let somebody_writes = async |zip: Vec<u8>| {
        session.names().await;
        session.server.delete(&session.at("site.zip")).await.expect("replaced");
        session.put("site.zip", &zip).await;
    };

    let first = landed(session.save(ZIPPED, b"the first save", look().await).await);
    assert_eq!(read(ZIPPED).await, b"the first save");
    assert_eq!(read(ZIPPED_TOO).await, bystander());
    assert_eq!(first.look, look().await, "the landed file's own look");

    somebody_writes(zip_of(b"the first save", b"a neighbor of theirs")).await;
    let second = landed(session.save(ZIPPED, b"the second save", first.look).await);
    assert_eq!(read(ZIPPED).await, b"the second save");
    assert_eq!(read(ZIPPED_TOO).await, b"a neighbor of theirs");
    assert_eq!(session.names().await, ["site.conf", "site.zip"], "no temp and no aside");

    somebody_writes(zip_of(b"theirs", b"a neighbor of theirs")).await;
    let outcome = session.save(ZIPPED, b"mine", second.look).await;
    assert!(
        matches!(outcome, SaveOutcome::OriginalChanged { now: Some(_) }),
        "{outcome:?}"
    );
    assert_eq!(read(ZIPPED).await, b"theirs");
    assert_eq!(session.names().await, ["site.conf", "site.zip"]);
}
