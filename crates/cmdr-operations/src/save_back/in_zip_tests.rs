//! A save into a zip, on the local disk and on a server: only the edited file is new, somebody
//! else's change is never lost, and a cancel or a drop at any step leaves one whole zip.

use std::io::{Read as _, Write as _};
use std::path::{Path, PathBuf};
use std::pin::Pin;
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;

use cmdr_archive::mutator::{AddEntry, AddSource, Changeset, NoHooks};
use cmdr_archive::{ArchiveFormat, ArchiveVolume, mutator};
use cmdr_fs::app_path;
use cmdr_fs::app_path::app_text::read_on_volume;
use cmdr_fs::metadata::{AttributeState, OwnerIds};
use cmdr_fs::testing::{TestDir, test_volume_id, wait_until_async};
use cmdr_fs::volume::host::VolumeHost;
use cmdr_fs::volume::{InMemoryVolume, SavedAccess, TaggedBy, Volume, VolumeId, root_volume_id};
use cmdr_operation_log::types::{Initiator, OperationId};
use zip::write::SimpleFileOptions;
use zip::{CompressionMethod, System, ZipArchive, ZipWriter};

use super::*;
use crate::CollectorEventSink;
use crate::archive_edit::ArchiveEditRequest;
use crate::manager::OperationSummaryText;
use crate::outage_slot::OutagePolicy;
use crate::save_back::{SaveBack, SaveProgress, StartedSave, report_to};
use crate::testing::TestOperations;
use crate::transfer::outage_volume_test_support::{OutageVolume, RenameDrop};
use crate::types::LifecycleStatus;

const OLD: &[u8] = b"the version in the zip";
const NEW: &[u8] = b"the version from the editor, longer";
const THEIRS: &[u8] = b"somebody else's";
const WAIT: Duration = Duration::from_secs(20);
const EDITED: &str = "docs/run.sh";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum On {
    LocalDisk,
    Server,
    /// An S3-shaped server: every write lands whole, and nothing is staged.
    ObjectStore,
}

const EVERYWHERE: [On; 3] = [On::LocalDisk, On::Server, On::ObjectStore];

/// A zip with the edited file in it, three others, and a comment.
fn old_zip() -> Vec<u8> {
    let mut cursor = std::io::Cursor::new(Vec::new());
    let mut writer = ZipWriter::new(&mut cursor);
    let plain = SimpleFileOptions::default();
    let mut add = |name: &str, bytes: &[u8], options: SimpleFileOptions| {
        writer.start_file(name, options).expect("start");
        writer.write_all(bytes).expect("write");
    };
    add("first.txt", b"first", plain);
    // Said to be a Unix one, or a Windows host's `zip` crate says DOS and the mode is gone.
    add(EDITED, OLD, plain.unix_permissions(0o755).system(System::Unix));
    add(
        "other.txt",
        b"other",
        plain.compression_method(CompressionMethod::Stored),
    );
    add("last.txt", b"last", plain);
    writer.set_comment("a comment").expect("comment");
    writer.finish().expect("finish");
    cursor.into_inner()
}

/// `zip` as another tool leaves it after `changes`.
fn changed(zip: &[u8], changes: &Changeset) -> Vec<u8> {
    let dir = TestDir::new("save-in-zip-outside");
    let at = dir.join("a.zip");
    std::fs::write(&at, zip).expect("write");
    mutator::apply(&at, changes, &NoHooks).expect("applies");
    std::fs::read(&at).expect("read")
}

fn putting(name: &str, bytes: &[u8], replaces: bool) -> Changeset {
    Changeset {
        adds: vec![AddEntry {
            inner_path: name.to_owned(),
            source: AddSource::Bytes(bytes.to_vec()),
        }],
        replaced_files: if replaces { vec![name.to_owned()] } else { Vec::new() },
        ..Changeset::default()
    }
}

/// Every file in `zip`, by name and content, in the zip's order.
fn files(zip: &[u8]) -> Vec<(String, Vec<u8>)> {
    let mut archive = ZipArchive::new(std::io::Cursor::new(zip)).expect("a whole zip");
    assert_eq!(archive.comment(), b"a comment");
    (0..archive.len())
        .map(|at| {
            let mut entry = archive.by_index(at).expect("an entry");
            let mut bytes = Vec::new();
            entry.read_to_end(&mut bytes).expect("reads whole");
            (entry.name().expect("a name").into_owned(), bytes)
        })
        .collect()
}

fn with(edited: &[u8]) -> Vec<(String, Vec<u8>)> {
    [
        ("first.txt", b"first".as_slice()),
        (EDITED, edited),
        ("other.txt", b"other"),
        ("last.txt", b"last"),
    ]
    .map(|(name, bytes)| (name.to_owned(), bytes.to_vec()))
    .to_vec()
}

struct Rig {
    engine: TestOperations,
    on: On,
    server: Arc<InMemoryVolume>,
    /// The volume the zip is on, as the engine reaches it.
    parent: Arc<dyn Volume>,
    zip: AppPathBuf,
    dir: TestDir,
}

impl Rig {
    async fn new(on: On) -> Self {
        Self::with_zip(on, &old_zip()).await
    }

    async fn with_zip(on: On, zip: &[u8]) -> Self {
        let server = match on {
            On::ObjectStore => a_store(),
            On::LocalDisk | On::Server => InMemoryVolume::new("Server"),
        };
        Self::on_volume(on, zip, server).await
    }

    async fn on_volume(on: On, zip: &[u8], server: InMemoryVolume) -> Self {
        let server = Arc::new(server);
        Self::over(on, zip, Arc::clone(&server), server).await
    }

    async fn over(on: On, zip: &[u8], server: Arc<InMemoryVolume>, parent: Arc<dyn Volume>) -> Self {
        let engine = TestOperations::new();
        let dir = TestDir::new("save-in-zip");
        let (at, parent) = match on {
            On::LocalDisk => {
                std::fs::create_dir(dir.join("place")).expect("mkdir");
                let at = dir.join("place").join("a.zip");
                std::fs::write(&at, zip).expect("write the zip");
                engine.register_local_root();
                (
                    crate::testing::app_path_of(&at),
                    crate::host::testing::scratch_disk_root(),
                )
            }
            On::Server | On::ObjectStore => {
                server.create_directory(app_path!("/srv")).await.expect("folder");
                let at = app_path!("/srv/a.zip");
                server.create_file(at, zip).await.expect("the zip");
                engine.volumes().register(&id_of(on), Arc::clone(&parent));
                (at.to_owned(), parent)
            }
        };
        let rig = Self {
            engine,
            on,
            server,
            parent,
            zip: at,
            dir,
        };
        rig.engine.volumes().route(&rig.zip, RoutedKind::Archive, rig.archive());
        rig
    }

    /// The zip as a pane reads it, with nothing remembered.
    fn archive(&self) -> Arc<ArchiveVolume> {
        let host = VolumeHost::builder().runtime(tokio::runtime::Handle::current()).build();
        Arc::new(ArchiveVolume::new_at(
            Arc::clone(&self.parent),
            self.zip.clone(),
            ArchiveFormat::Zip,
            host,
        ))
    }

    fn inside(&self, name: &str) -> AppPathBuf {
        let joined = format!("{}/{name}", self.zip.wire());
        read_on_volume(&joined).expect("a path")
    }

    async fn look(&self, name: &str) -> OriginalLook {
        let looked = OriginalLook::at(&*self.archive(), &self.inside(name)).await;
        looked.expect("it's there").0
    }

    async fn zip_bytes(&self) -> Vec<u8> {
        match self.on {
            On::LocalDisk => std::fs::read(self.native()).expect("read"),
            On::Server | On::ObjectStore => {
                let mut stream = self.server.open_read_stream(&self.zip).await.expect("opens");
                let mut bytes = Vec::new();
                while let Some(chunk) = stream.next_chunk().await {
                    bytes.extend(chunk.expect("a chunk"));
                }
                bytes
            }
        }
    }

    fn native(&self) -> PathBuf {
        self.zip.to_native().expect("a local path")
    }

    /// Another app, or somebody else on the server, saves the zip.
    fn outsider(&self) -> impl Fn(Vec<u8>) + Send + Sync + 'static {
        let (on, server, zip) = (self.on, Arc::clone(&self.server), self.zip.clone());
        move |bytes| match on {
            On::LocalDisk => {
                let at = zip.to_native().expect("a local path");
                let aside = at.with_extension("theirs");
                std::fs::write(&aside, bytes).expect("write");
                std::fs::rename(&aside, &at).expect("rename");
            }
            On::Server | On::ObjectStore => server.replace_file_from_outside(&zip, bytes, 7),
        }
    }

    /// What's in the zip's folder.
    async fn beside(&self) -> Vec<String> {
        let mut names: Vec<String> = match self.on {
            On::LocalDisk => std::fs::read_dir(self.dir.join("place"))
                .expect("list")
                .map(|entry| entry.expect("entry").file_name().to_string_lossy().into_owned())
                .collect(),
            On::Server | On::ObjectStore => {
                let listed = self.server.list_directory(app_path!("/srv"), None).await;
                let listed = listed.expect("lists").into_iter();
                listed.map(|entry| entry.name.wire().into_owned()).collect()
            }
        };
        names.sort();
        names
    }

    fn snapshot(&self, bytes: &[u8]) -> PathBuf {
        let name = format!("snapshot-{}", cmdr_operation_log::new_operation_id());
        let path = self.dir.join(name);
        std::fs::write(&path, bytes).expect("snapshot");
        path
    }

    async fn save_of(&self, name: &str, bytes: &[u8]) -> SaveBack {
        SaveBack {
            volume_id: id_of(self.on),
            path: self.inside(name),
            snapshot: self.snapshot(bytes),
            over: self.look(name).await,
            place: None,
            entry: None,
        }
    }

    async fn save(&self) -> SaveBack {
        self.save_of(EDITED, NEW).await
    }

    async fn run(&self, save: SaveBack, on_progress: impl Fn(SaveProgress) + Send + Sync + 'static) -> SaveOutcome {
        ended(self.engine.save_back(save, Arc::new(on_progress))).await
    }

    async fn assert_holds(&self, expected: Vec<(String, Vec<u8>)>, label: &str) {
        assert_eq!(files(&self.zip_bytes().await), expected, "{label}");
        assert_eq!(self.beside().await, ["a.zip"], "{label}: no temp");
    }
}

fn a_store() -> InMemoryVolume {
    InMemoryVolume::new("Store")
        .with_whole_publish()
        .with_version_tags(TaggedBy::Write)
}

fn id_of(on: On) -> VolumeId {
    match on {
        On::LocalDisk => root_volume_id(),
        On::Server => test_volume_id("server"),
        On::ObjectStore => test_volume_id("store"),
    }
}

async fn ended(save: StartedSave) -> SaveOutcome {
    let ended = tokio::time::timeout(WAIT, save.ended()).await;
    ended.expect("the save ends").expect("and says how")
}

#[track_caller]
fn landed(outcome: SaveOutcome, label: &str) -> SaveLanded {
    match outcome {
        SaveOutcome::Landed(landed) => landed,
        other => panic!("{label}: it didn't land: {other:?}"),
    }
}

fn quiet(_: SaveProgress) {}

/// `act`, the first time it's called.
fn once(act: impl Fn() + Send + Sync + 'static) -> impl Fn() + Send + Sync + 'static {
    let done = OnceLock::new();
    move || {
        if done.set(()).is_ok() {
            act();
        }
    }
}

// ── Landing ──────────────────────────────────────────────────────────────────

#[tokio::test]
async fn a_save_changes_its_file_alone_and_the_next_one_goes_over_it() {
    for on in EVERYWHERE {
        let label = format!("{on:?}");
        let rig = Rig::new(on).await;
        let first = landed(rig.run(rig.save().await, quiet).await, &label);
        rig.assert_holds(with(NEW), &label).await;
        assert_eq!(first.path, rig.inside(EDITED), "{label}");
        assert!(!first.owner_changed && !first.mode_changed, "{label}");
        let now = rig.look(EDITED).await;
        assert_eq!(first.look, now, "{label}: the look is the landed file's");
        // The operation log goes by these two.
        assert_eq!(first.look.size(), now.size(), "{label}");
        assert_eq!(first.look.modified_at(), now.modified_at(), "{label}");
        let row = rig.archive().get_metadata(&rig.inside(EDITED)).await.expect("a row");
        assert_eq!(row.permissions, 0o755, "{label}: it still runs");

        let again = SaveBack {
            snapshot: rig.snapshot(b"once more"),
            over: first.look,
            ..rig.save().await
        };
        landed(rig.run(again, quiet).await, &label);
        rig.assert_holds(with(b"once more"), &label).await;
    }
}

/// Saving a hundred times must not make the zip bigger each time.
#[tokio::test]
async fn a_zip_doesnt_grow_with_each_save() {
    let rig = Rig::new(On::LocalDisk).await;
    landed(rig.run(rig.save().await, quiet).await, "first");
    let size = rig.zip_bytes().await.len();
    for _ in 0..3 {
        landed(rig.run(rig.save().await, quiet).await, "again");
    }
    assert_eq!(rig.zip_bytes().await.len(), size);
}

/// The zip itself stays as private as it was, and a zip that changes hands says so. In a new group,
/// the group gets no more than everybody has.
#[tokio::test]
async fn a_servers_zip_keeps_its_own_mode() {
    for (mode, left) in [(0o600, 0o600), (0o640, 0o600), (0o664, 0o644)] {
        let rig = Rig::new(On::Server).await;
        let now = rig.server.read_attributes(&rig.zip).await.expect("reads");
        let to = AttributeState {
            mode: Some(mode),
            ..now
        };
        rig.server.write_attributes(&rig.zip, &to).await.expect("chmod");
        rig.server.set_owner(&rig.zip, OwnerIds { user: 33, group: 33 });
        let landed = landed(rig.run(rig.save().await, quiet).await, "lands");
        let now = rig.server.read_attributes(&rig.zip).await.expect("reads");
        assert_eq!(now.mode, Some(left), "{mode:o}");
        assert!(landed.owner_changed);
    }
}

/// An object store's word on who may open the ZIP reaches the save, and a store that would change it
/// keeps the old zip.
#[tokio::test]
async fn an_object_stores_word_on_the_zips_access_reaches_the_save() {
    let rig = Rig::on_volume(On::ObjectStore, &old_zip(), a_store().with_access(SavedAccess::Unsure)).await;
    let landed = landed(rig.run(rig.save().await, quiet).await, "lands");
    assert!(landed.unsure.access && !landed.unsure.tags);
    let said = rig.engine.events().leftovers_kept.lock_ignore_poison().clone();
    assert!(said.is_empty(), "the file's own row says it: {said:?}");

    let rig = Rig::on_volume(
        On::ObjectStore,
        &old_zip(),
        a_store().with_access(SavedAccess::WouldChange),
    )
    .await;
    let outcome = rig.run(rig.save().await, quiet).await;
    assert!(
        matches!(outcome, SaveOutcome::Refused(SaveRefusal::AccessWouldChange)),
        "{outcome:?}"
    );
    rig.assert_holds(with(OLD), "refused").await;
}

/// A folder can be called `site.zip`.
#[tokio::test]
async fn a_folder_named_like_a_zip_is_a_folder() {
    let rig = Rig::new(On::Server).await;
    let file = app_path!("/srv/folder.zip/a.txt");
    rig.server
        .create_directory(app_path!("/srv/folder.zip"))
        .await
        .expect("folder");
    rig.server.create_file(file, OLD).await.expect("file");
    let save = SaveBack {
        path: file.to_owned(),
        over: OriginalLook::of(&rig.server.get_metadata(file).await.expect("there")),
        ..rig.save().await
    };
    landed(rig.run(save, quiet).await, "folder");
    assert_eq!(
        rig.server.get_metadata(file).await.expect("there").size,
        Some(NEW.len() as u64)
    );
}

// ── Changed meanwhile ────────────────────────────────────────────────────────

/// When somebody else saves: before the save starts, while it rewrites or uploads, and with only
/// the swap left.
const MOMENTS: [&str; 3] = ["before", "running", "finishing"];

async fn save_with_an_outsider(on: On, moment: &'static str, theirs: Vec<u8>) -> (Rig, SaveOutcome) {
    let rig = Rig::new(on).await;
    let save = rig.save().await;
    let outsider = rig.outsider();
    let act = once(move || outsider(theirs.clone()));
    if moment == "before" {
        act();
    }
    let outcome = rig
        .run(save, move |said| {
            let now = match said {
                SaveProgress::Uploading { .. } => "running",
                SaveProgress::Finishing => "finishing",
                SaveProgress::WaitingForServer => return,
            };
            if now == moment {
                act();
            }
        })
        .await;
    (rig, outcome)
}

/// Somebody saves the very file: theirs stays until the person says yes to that one.
#[tokio::test]
async fn a_file_somebody_else_saved_stays_at_every_step() {
    for on in EVERYWHERE {
        for moment in MOMENTS {
            let label = format!("{on:?}, {moment}");
            let theirs = changed(&old_zip(), &putting(EDITED, THEIRS, true));
            let (rig, outcome) = save_with_an_outsider(on, moment, theirs).await;
            let SaveOutcome::OriginalChanged { now: Some(now) } = outcome else {
                panic!("{label}: {outcome:?}");
            };
            assert_eq!(now.size(), Some(THEIRS.len() as u64), "{label}");
            assert_eq!(now, rig.look(EDITED).await, "{label}: the look of what's there");
            rig.assert_holds(with(THEIRS), &label).await;

            let over = SaveBack {
                over: now,
                ..rig.save().await
            };
            landed(rig.run(over, quiet).await, &label);
            rig.assert_holds(with(NEW), &label).await;
        }
    }
}

/// Somebody saves ANOTHER file of the zip, adds one, or takes one out: the save lands, and so did
/// theirs.
#[tokio::test]
async fn a_change_to_another_file_is_kept_and_isnt_a_conflict() {
    for on in EVERYWHERE {
        for moment in MOMENTS {
            for (what, changes) in [
                ("saved", putting("other.txt", THEIRS, true)),
                ("added", putting("theirs.txt", THEIRS, false)),
                (
                    "deleted",
                    Changeset {
                        deletes: vec!["other.txt".to_owned()],
                        ..Changeset::default()
                    },
                ),
            ] {
                let label = format!("{on:?}, {moment}, {what}");
                let theirs = changed(&old_zip(), &changes);
                let expected: Vec<_> = files(&theirs)
                    .into_iter()
                    .map(|(name, bytes)| match name == EDITED {
                        true => (name, NEW.to_vec()),
                        false => (name, bytes),
                    })
                    .collect();
                let (rig, outcome) = save_with_an_outsider(on, moment, theirs).await;
                landed(outcome, &label);
                rig.assert_holds(expected, &label).await;
            }
        }
    }
}

/// A zip somebody never stops writing: the save gives up and says so, and theirs stays.
#[tokio::test]
async fn a_zip_that_keeps_changing_ends_the_save() {
    for on in EVERYWHERE {
        let label = format!("{on:?}");
        let rig = Rig::new(on).await;
        let (outsider, round) = (rig.outsider(), Mutex::new(0_usize));
        let outcome = rig
            .run(rig.save().await, move |said| {
                if said == SaveProgress::Finishing {
                    let mut round = round.lock_ignore_poison();
                    *round += 1;
                    outsider(changed(&old_zip(), &putting("theirs.txt", &vec![b'x'; *round], false)));
                }
            })
            .await;
        let SaveOutcome::Refused(SaveRefusal::Other(why)) = outcome else {
            panic!("{label}: {outcome:?}");
        };
        assert!(
            matches!(*why, WriteOperationError::ArchiveChangedMeanwhile { .. }),
            "{label}: {why:?}"
        );
        let now = files(&rig.zip_bytes().await);
        assert_eq!(now.last().map(|(name, _)| name.as_str()), Some("theirs.txt"), "{label}");
        assert!(now.contains(&(EDITED.to_owned(), OLD.to_vec())), "{label}");
    }
}

// ── Taking turns ─────────────────────────────────────────────────────────────

/// Two files of one zip, saved at once: neither meets the other's save as somebody else's.
#[tokio::test]
async fn two_files_in_one_zip_take_turns() {
    for on in EVERYWHERE {
        let label = format!("{on:?}");
        let rig = Rig::new(on).await;
        let (one, other) = (rig.save().await, rig.save_of("other.txt", THEIRS).await);
        let running = Arc::new(Mutex::new(Vec::new()));
        let watch = || {
            let (engine, running): (crate::Operations, _) = (rig.engine.clone(), Arc::clone(&running));
            Arc::new(move |_: SaveProgress| {
                let rows = engine.list_operations();
                let count = rows.iter().filter(|row| row.status == LifecycleStatus::Running).count();
                running.lock_ignore_poison().push(count);
            })
        };
        let one = rig.engine.save_back(one, watch());
        let other = rig.engine.save_back(other, watch());
        landed(ended(one).await, &label);
        let second = landed(ended(other).await, &label);
        assert_eq!(second.look, rig.look("other.txt").await, "{label}");
        let mut expected = with(NEW);
        expected[2].1 = THEIRS.to_vec();
        rig.assert_holds(expected, &label).await;
        assert!(running.lock_ignore_poison().iter().all(|count| *count == 1), "{label}");
    }
}

/// The same with Cmdr's own delete in that zip, in either order.
#[tokio::test]
async fn a_save_and_a_delete_in_its_zip_take_turns() {
    for on in EVERYWHERE {
        for save_first in [true, false] {
            let label = format!("{on:?}, save first: {save_first}");
            let rig = Rig::new(on).await;
            let save = rig.save().await;
            let events = Arc::new(CollectorEventSink::new());
            let request = ArchiveEditRequest {
                archive_path: rig.zip.clone(),
                parent_volume_id: id_of(on),
                changeset: Changeset {
                    deletes: vec!["other.txt".to_owned()],
                    ..Changeset::default()
                },
                summary: OperationSummaryText::default(),
                preview_id: None,
                packed_by: None,
                initiator: Initiator::User,
            };
            let delete = rig.engine.archive_edit_start(events.clone(), request, 50);
            let started = if save_first {
                let started = rig.engine.save_back(save, Arc::new(quiet));
                delete.await.expect("starts");
                started
            } else {
                delete.await.expect("starts");
                rig.engine.save_back(save, Arc::new(quiet))
            };
            landed(ended(started).await, &label);
            wait_until_async(WAIT, "the delete ends", || rig.engine.list_operations().is_empty()).await;
            assert!(events.errors.lock_ignore_poison().is_empty(), "{label}");
            let mut expected = with(NEW);
            expected.remove(2);
            rig.assert_holds(expected, &label).await;
        }
    }
}

/// ❗ One zip under two names, through a link to its folder, is still one zip: two edits at once
/// would end with one refused, or doing its work twice.
#[cfg(unix)]
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn edits_through_a_link_and_past_it_take_turns() {
    let rig = Rig::new(On::LocalDisk).await;
    std::os::unix::fs::symlink(rig.dir.join("place"), rig.dir.join("link")).expect("a link");
    let linked = crate::testing::app_path_of(&rig.dir.join("link").join("a.zip"));
    rig.engine.volumes().route(&linked, RoutedKind::Archive, rig.archive());
    let through = read_on_volume(&format!("{}/{EDITED}", linked.wire())).expect("a path");
    let through = SaveBack {
        path: through,
        ..rig.save().await
    };
    let past = rig.save_of("other.txt", b"mine").await;

    // Each says when it works on the zip, and lingers there for the other one to show up.
    let inside = Arc::new(Mutex::new((0_u32, false)));
    let works = |inside: &Arc<Mutex<(u32, bool)>>| {
        let (inside, once) = (Arc::clone(inside), OnceLock::new());
        move |_: SaveProgress| {
            if once.set(()).is_err() {
                return;
            }
            let arrive = |by: i64| {
                let mut inside = inside.lock_ignore_poison();
                inside.0 = inside.0.saturating_add_signed(by as i32);
                inside.1 |= inside.0 > 1;
            };
            arrive(1);
            // allowed-test-sleep: the time the other edit gets to show up, on the blocking pool
            std::thread::sleep(Duration::from_millis(300));
            arrive(-1);
        }
    };
    let first = rig.engine.save_back(through, Arc::new(works(&inside)));
    let second = rig.engine.save_back(past, Arc::new(works(&inside)));
    let (first, second) = tokio::join!(ended(first), ended(second));

    assert!(!inside.lock_ignore_poison().1, "both at once: {first:?}, {second:?}");
    landed(first, "through the link");
    landed(second, "past it");
    let mut expected = with(NEW);
    expected[2].1 = b"mine".to_vec();
    rig.assert_holds(expected, "both saves").await;
}

/// A save that waits for its turn is as easy to cancel as any other.
#[cfg(unix)]
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_save_waiting_for_its_zip_can_be_canceled() {
    let rig = Rig::new(On::LocalDisk).await;
    let turn = rig
        .engine
        .new_state()
        .scope()
        .stores()
        .zip_turns()
        .take(rig.parent.as_ref(), &id_of(rig.on), &rig.zip)
        .await;
    let save = rig.engine.save_back(rig.save().await, Arc::new(quiet));
    let id = save.operation_id.clone();
    wait_until_async(WAIT, "it runs", || {
        rig.engine.manager().lifecycle_status(&id) == Some(LifecycleStatus::Running)
    })
    .await;
    rig.engine.cancel_operation(&id);
    assert!(matches!(ended(save).await, SaveOutcome::Canceled));
    drop(turn);
    rig.assert_holds(with(OLD), "canceled").await;
}

/// A big copy to the zip's drive holds that drive's lane. The save doesn't wait for it.
#[tokio::test]
async fn a_save_never_waits_behind_a_transfer_to_the_zips_drive() {
    use crate::manager::OperationDescriptor;
    use crate::types::{RollbackSupport, WriteOperationType};
    for on in EVERYWHERE {
        let rig = Rig::new(on).await;
        let descriptor = OperationDescriptor {
            operation_id: cmdr_operation_log::new_operation_id(),
            operation_type: WriteOperationType::Copy,
            lanes: vec![rig.parent.lane_key()],
            volume_ids: vec![id_of(on)],
            summary: OperationSummaryText::default(),
            footprint: crate::manager::Footprint::nothing(),
            rollback_support: RollbackSupport::Supported,
            preview_id: None,
            reverses: None,
        };
        let forever =
            |_: crate::Operations| -> Pin<Box<dyn Future<Output = ()> + Send>> { Box::pin(std::future::pending()) };
        rig.engine
            .manager()
            .spawn_managed(descriptor, rig.engine.new_state(), Box::new(forever));
        landed(rig.run(rig.save().await, quiet).await, "beside a copy");
    }
}

// ── Cancel ───────────────────────────────────────────────────────────────────

/// Before the first byte, and in the middle of the rewrite or the upload.
#[tokio::test]
async fn a_cancel_leaves_the_old_zip_whole() {
    for (on, midway) in [
        (On::LocalDisk, false),
        (On::LocalDisk, true),
        (On::Server, false),
        (On::ObjectStore, false),
    ] {
        let label = format!("{on:?}, midway: {midway}");
        let rig = Rig::new(on).await;
        let before = rig.zip_bytes().await;
        let engine: crate::Operations = rig.engine.clone();
        let cancel = once(move || {
            for row in engine.list_operations() {
                engine.cancel_operation(&OperationId::from_wire(row.operation_id));
            }
        });
        let outcome = rig
            .run(rig.save().await, move |said| {
                if matches!(said, SaveProgress::Uploading { done, .. } if (done > 0) == midway) {
                    cancel();
                }
            })
            .await;
        assert!(matches!(outcome, SaveOutcome::Canceled), "{label}: {outcome:?}");
        assert_eq!(rig.zip_bytes().await, before, "{label}");
        assert_eq!(rig.beside().await, ["a.zip"], "{label}: no temp");
        // The next one starts afresh.
        landed(rig.run(rig.save().await, quiet).await, &label);
    }
}

// ── What it can't do ─────────────────────────────────────────────────────────

#[tokio::test]
async fn what_cant_be_saved_says_why_and_changes_nothing() {
    use cmdr_archive::test_fixtures::{build_aes_zip, encrypted_entry, plain_entry};

    for on in EVERYWHERE {
        // The file is gone from the zip.
        let rig = Rig::new(on).await;
        let save = rig.save().await;
        let without = Changeset {
            deletes: vec![EDITED.to_owned()],
            ..Changeset::default()
        };
        rig.outsider()(changed(&old_zip(), &without));
        let outcome = rig.run(save, quiet).await;
        assert!(
            matches!(outcome, SaveOutcome::Refused(SaveRefusal::Gone)),
            "{outcome:?}"
        );

        // A folder has its name.
        let rig = Rig::new(on).await;
        let save = rig.save().await;
        let folder = Changeset {
            mkdirs: vec![EDITED.to_owned()],
            ..without
        };
        rig.outsider()(changed(&old_zip(), &folder));
        let outcome = rig.run(save, quiet).await;
        assert!(
            matches!(outcome, SaveOutcome::Refused(SaveRefusal::NotAFile)),
            "{outcome:?}"
        );

        // It's encrypted now: a save would leave it open to read.
        let rig = Rig::new(on).await;
        let save = rig.save().await;
        let locked = [encrypted_entry(EDITED, OLD), plain_entry("other.txt", "other")];
        let locked = build_aes_zip(&locked, "hunter2", zip::AesMode::Aes256);
        rig.outsider()(locked.clone());
        let outcome = rig.run(save, quiet).await;
        assert!(
            matches!(outcome, SaveOutcome::Refused(SaveRefusal::ZipCantChange)),
            "{outcome:?}"
        );
        assert_eq!(rig.zip_bytes().await, locked);

        // The zip is gone.
        let rig = Rig::new(on).await;
        let save = rig.save().await;
        match on {
            On::LocalDisk => std::fs::remove_file(rig.native()).expect("removed"),
            On::Server | On::ObjectStore => rig.server.delete(&rig.zip).await.expect("deleted"),
        }
        let outcome = rig.run(save, quiet).await;
        assert!(
            matches!(outcome, SaveOutcome::Refused(SaveRefusal::ZipGone)),
            "{outcome:?}"
        );
        assert_eq!(rig.beside().await, Vec::<String>::new());
    }
}

/// Another file's password is no reason to refuse: that one is carried over as it is.
#[tokio::test]
async fn an_encrypted_file_beside_it_still_opens_with_its_password() {
    use cmdr_archive::test_fixtures::{build_aes_zip, encrypted_entry, plain_entry};
    for on in EVERYWHERE {
        let zip = [plain_entry(EDITED, OLD), encrypted_entry("secret.txt", "secret")];
        let rig = Rig::with_zip(on, &build_aes_zip(&zip, "hunter2", zip::AesMode::Aes256)).await;
        landed(rig.run(rig.save().await, quiet).await, "beside a secret");
        let mut archive = ZipArchive::new(std::io::Cursor::new(rig.zip_bytes().await)).expect("whole");
        let mut secret = Vec::new();
        let mut entry = archive.by_name_decrypt("secret.txt", b"hunter2").expect("opens");
        entry.read_to_end(&mut secret).expect("reads");
        assert_eq!(secret, b"secret");
    }
}

#[cfg(unix)]
#[tokio::test]
async fn a_zip_in_a_folder_that_takes_no_writes_is_refused() {
    use std::os::unix::fs::PermissionsExt as _;
    let rig = Rig::new(On::LocalDisk).await;
    let folder = rig.dir.join("place");
    let chmod = |mode| std::fs::set_permissions(&folder, std::fs::Permissions::from_mode(mode)).expect("chmod");
    let save = rig.save().await;
    chmod(0o555);
    let outcome = rig.run(save, quiet).await;
    chmod(0o755);
    assert!(
        matches!(outcome, SaveOutcome::Refused(SaveRefusal::NoPermission)),
        "{outcome:?}"
    );
    rig.assert_holds(with(OLD), "read-only").await;
}

/// The local disk's zip behind a link: the zip changes, and the link stays one.
#[cfg(unix)]
#[tokio::test]
async fn a_link_to_a_local_zip_stays_a_link() {
    let rig = Rig::new(On::LocalDisk).await;
    let real = rig.dir.join("real.zip");
    std::fs::rename(rig.native(), &real).expect("moved");
    std::os::unix::fs::symlink(&real, rig.native()).expect("link");
    landed(rig.run(rig.save().await, quiet).await, "link");
    assert!(std::fs::symlink_metadata(rig.native()).expect("there").is_symlink());
    assert_eq!(files(&std::fs::read(&real).expect("read")), with(NEW));
}

/// A server that can't say where a link leads: a swap would put the zip in the link's place.
#[tokio::test]
async fn a_link_to_a_servers_zip_is_refused() {
    let server = Arc::new(InMemoryVolume::new("Server").with_links());
    let rig = Rig::over(On::Server, &old_zip(), Arc::clone(&server), server).await;
    let save = rig.save().await;
    rig.server.delete(&rig.zip).await.expect("deleted");
    rig.server
        .plant_symlink(Path::new("/srv/a.zip"), Path::new("elsewhere.zip"));
    let outcome = rig.run(save, quiet).await;
    assert!(
        matches!(outcome, SaveOutcome::Refused(SaveRefusal::LinkOutOfReach)),
        "{outcome:?}"
    );
}

// ── Beside it ────────────────────────────────────────────────────────────────

#[tokio::test]
async fn a_copy_of_the_edit_goes_into_the_zip_under_the_next_free_name() {
    for on in EVERYWHERE {
        let label = format!("{on:?}");
        let rig = Rig::new(on).await;
        let mut expected = with(OLD);
        for name in ["docs/run (my edit).sh", "docs/run (my edit 2).sh"] {
            let snapshot = rig.snapshot(name.as_bytes());
            let save = rig
                .engine
                .save_beside(id_of(on), rig.inside(EDITED), None, None, snapshot, Arc::new(quiet));
            let landed = landed(ended(save).await, &label);
            assert_eq!(landed.path, rig.inside(name), "{label}");
            assert_eq!(landed.look, rig.look(name).await, "{label}");
            let row = rig.archive().get_metadata(&landed.path).await.expect("a row");
            assert_eq!(row.permissions, 0o755, "{label}: the edited file's");
            expected.push((name.to_owned(), name.as_bytes().to_vec()));
            rig.assert_holds(expected.clone(), &label).await;
        }
    }
}

// ── A server that drops ──────────────────────────────────────────────────────

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Cut {
    Pull,
    Upload,
    AsideUnsent,
    AsideUnanswered,
    RenameUnsent,
    RenameUnanswered,
}

const EVERY_CUT: [Cut; 6] = [
    Cut::Pull,
    Cut::Upload,
    Cut::AsideUnsent,
    Cut::AsideUnanswered,
    Cut::RenameUnsent,
    Cut::RenameUnanswered,
];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Meanwhile {
    ComesBack,
    StaysGone,
    Cancel,
}

/// One save on a server that goes away at `cut`, driven without the queue so its patience can be short.
async fn dropping(cut: Cut, meanwhile: Meanwhile) -> (Rig, SaveOutcome) {
    const CADENCE: &[Duration] = &[Duration::from_millis(10), Duration::from_millis(20)];
    let label = format!("zip-{cut:?}-{meanwhile:?}");
    let server = Arc::new(InMemoryVolume::new("Server"));
    let nas = OutageVolume::forwarding(Arc::clone(&server), &label);
    let rig = Rig::over(On::Server, &old_zip(), server, Arc::clone(&nas) as Arc<dyn Volume>).await;
    let look = rig.look(EDITED).await;
    let snapshot = rig.snapshot(NEW);
    let zip = Path::new("/srv/a.zip");
    match cut {
        Cut::Pull => nas.drop_mid_read(10),
        Cut::Upload => nas.drop_at_write(0),
        Cut::AsideUnsent => nas.drop_at_rename_of(zip, RenameDrop::BeforeTheServerSeesIt),
        Cut::AsideUnanswered => nas.drop_at_rename_of(zip, RenameDrop::AfterTheServerPerformsIt),
        Cut::RenameUnsent => nas.drop_at_rename_onto(zip, RenameDrop::BeforeTheServerSeesIt),
        Cut::RenameUnanswered => nas.drop_at_rename_onto(zip, RenameDrop::AfterTheServerPerformsIt),
    }
    let budget = match meanwhile {
        Meanwhile::StaysGone => Duration::from_millis(200),
        _ => Duration::from_secs(30),
    };
    let state = Arc::new(
        rig.engine
            .new_operation_state(Duration::from_millis(50))
            .with_in_flight_ledger(crate::in_flight_temps::Ledger::for_test())
            .with_outage_policy(OutagePolicy {
                budget,
                cadence: CADENCE,
                poll_every: Duration::from_millis(5),
                attempt_timeout: Duration::from_secs(1),
            }),
    );
    let op = rig.engine.register_state(&format!("op-{label}"), Arc::clone(&state));
    let progress = report_to(&state, op.id(), None, Arc::new(quiet));
    let during = {
        let (state, nas) = (Arc::clone(&state), Arc::clone(&nas));
        let (engine, id): (crate::Operations, _) = (rig.engine.clone(), op.id().clone());
        tokio::spawn(async move {
            wait_until_async(WAIT, "the save waits for the server", || {
                state.outage.waiting_for().is_some()
            })
            .await;
            match meanwhile {
                Meanwhile::ComesBack => nas.become_reachable(),
                Meanwhile::Cancel => {
                    engine.cancel_write_operation(&id, false);
                }
                Meanwhile::StaysGone => {}
            }
        })
    };
    let (path, parent) = (rig.inside(EDITED), Arc::clone(&rig.parent));
    let placing = Placing {
        state: &state,
        volume: &parent,
        volume_id: &id_of(On::Server),
        path: &path,
        local: &snapshot,
        progress: Some(&progress),
    };
    let outcome = tokio::time::timeout(WAIT, placing.over(look)).await.expect("it ends");
    during.abort();
    (rig, outcome)
}

#[tokio::test]
async fn a_server_that_comes_back_gets_the_save_wherever_it_dropped() {
    for cut in EVERY_CUT {
        let label = format!("{cut:?}");
        let (rig, outcome) = dropping(cut, Meanwhile::ComesBack).await;
        landed(outcome, &label);
        rig.assert_holds(with(NEW), &label).await;
    }
}

/// Whatever the drop cut off, one whole zip is there: under its name, or beside it for the drive's
/// next arrival to settle.
#[tokio::test]
async fn a_server_that_stays_away_is_left_with_a_whole_zip() {
    for cut in EVERY_CUT {
        for meanwhile in [Meanwhile::StaysGone, Meanwhile::Cancel] {
            let label = format!("{cut:?}/{meanwhile:?}");
            let (rig, outcome) = dropping(cut, meanwhile).await;
            let before_the_landing = matches!(cut, Cut::Pull | Cut::Upload);
            match (meanwhile, before_the_landing) {
                (Meanwhile::Cancel, true) => {
                    assert!(matches!(outcome, SaveOutcome::Canceled), "{label}: {outcome:?}");
                }
                _ => assert!(
                    matches!(
                        outcome,
                        SaveOutcome::ServerAway | SaveOutcome::Canceled | SaveOutcome::Refused(SaveRefusal::Other(_))
                    ),
                    "{label}: {outcome:?}"
                ),
            }
            let names = rig.beside().await;
            let mut whole = 0;
            for name in &names {
                let at = read_on_volume(&format!("/srv/{name}")).expect("a path");
                let mut stream = rig.server.open_read_stream(&at).await.expect("opens");
                let mut bytes = Vec::new();
                while let Some(chunk) = stream.next_chunk().await {
                    bytes.extend(chunk.expect("a chunk"));
                }
                if ZipArchive::new(std::io::Cursor::new(&bytes)).is_ok() {
                    let held = files(&bytes);
                    assert!(held == with(OLD) || held == with(NEW), "{label}: {name}");
                    whole += 1;
                }
            }
            assert!(whole >= 1, "{label}: {names:?}");
            if before_the_landing {
                assert_eq!(files(&rig.zip_bytes().await), with(OLD), "{label}");
            }
        }
    }
}

// ── Its stack ────────────────────────────────────────────────────────────────

const HALF_A_WORKERS_STACK: usize = 1024 * 1024;

/// The version from before the edit, whichever edit it is.
struct OneOriginal(PathBuf);

impl crate::host::KeptOriginals for OneOriginal {
    fn original_of<'a>(&'a self, _: &'a OperationId) -> Pin<Box<dyn Future<Output = Option<PathBuf>> + Send + 'a>> {
        Box::pin(std::future::ready(Some(self.0.clone())))
    }

    fn place_of(&self, _: &OperationId) -> Option<cmdr_fs::volume::host::same_place::PlaceLook> {
        None
    }

    fn went_back(&self, _: &OperationId, _: &VolumeId, _: &SaveLanded) {}
}

async fn saved_and_undone_on_this_runtime() {
    let mut rig = Rig::new(On::Server).await;
    let log = crate::testing::TestOperationLog::opened("save-in-zip-stack");
    let host = VolumeHost::builder().runtime(tokio::runtime::Handle::current()).build();
    let kept = Arc::new(OneOriginal(rig.snapshot(OLD)));
    // ❌ Not the shared fallback runtime, whose workers have a whole stack.
    rig.engine = TestOperations::with(|b| {
        b.operation_log(log.log().clone())
            .kept_originals(kept)
            .volume_host(host)
    });
    let volumes = rig.engine.volumes();
    volumes.register(&id_of(rig.on), Arc::clone(&rig.parent));
    volumes.route(&rig.zip, RoutedKind::Archive, rig.archive());

    let op_id = cmdr_operation_log::new_operation_id();
    let save = SaveBack {
        entry: Some(crate::save_back::EditEntry {
            op_id: op_id.clone(),
            initiator: Initiator::User,
            original: cmdr_operation_log::writer::EditOriginal::Kept,
            puts_original_back: false,
        }),
        ..rig.save().await
    };
    landed(rig.run(save, quiet).await, "the save");
    rig.assert_holds(with(NEW), "the save").await;
    let undo = rig
        .engine
        .undo_edit(&op_id, Initiator::User, None, Arc::new(CollectorEventSink::new()));
    let undone = undo.expect("it can be undone").ended().await.expect("it ends");
    assert!(undone.landed.is_some(), "{:?}", undone.report);
    rig.assert_holds(with(OLD), "the undo").await;
}

/// The deepest way to a landing: a save, and its undo, into a zip on a server. ❗ An overflow aborts the
/// app. Half a worker's stack, since a real server's client needs the rest (`transfer/volume/DETAILS.md`
/// § "A copy fits a worker's stack").
#[test]
fn a_save_into_a_servers_zip_and_its_undo_fit_half_a_workers_stack() {
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .thread_stack_size(HALF_A_WORKERS_STACK)
        .enable_all()
        .build()
        .expect("the runtime starts");
    let run = runtime.spawn(saved_and_undone_on_this_runtime());
    runtime.block_on(run).expect("it ends without a panic");
}
