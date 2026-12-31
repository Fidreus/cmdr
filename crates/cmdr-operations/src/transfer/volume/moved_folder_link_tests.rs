//! A moved folder that holds a link to another folder, on a server whose listing calls the link
//! a link and no folder (SFTP, NFS). Streaming it as a file is refused, so the move stopped there.
//!
//! The source is a real folder behind a wrapper that lists as those servers do, so the links are
//! real, and following one really would read or remove what's behind it.

use std::future::Future;
use std::path::{Path, PathBuf};
use std::pin::Pin;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use cmdr_fs::app_path;
use cmdr_fs::app_path::{AppPath, AppPathBuf};
use cmdr_fs::entry::FileEntry;
use cmdr_fs::ignore_poison::IgnorePoison;
use cmdr_fs::metadata::{MetadataAsk, MetadataCaps, MetadataClasses};
use cmdr_fs::testing::{TestDir, symlink, test_volume_id, wait_until_async};
use cmdr_fs::volume::{BackendKind, InMemoryVolume, Volume, VolumeError, VolumeReadStream};
use cmdr_local::LocalVolume;
use cmdr_operation_log::types::OperationId;

use super::move_cross::move_volumes_with_progress;
use super::rename_merge_test_support::{exists, mkdir, read, write_file};
use crate::carry_on_retry_tests::stands;
use crate::event_sinks::CollectorEventSink;
use crate::testing::{TestOperations, app_path_buf, app_path_of};
use crate::types::{ConflictResolution, VolumeCopyConfig, WriteCompleteEvent};
use crate::undo_test_support::{Journaled, Route};

/// A real folder that lists a link as only a link, whatever it leads to.
struct ListsLinksAsLinks {
    inner: Arc<LocalVolume>,
    reads_targets: bool,
    /// The file it won't open the next time somebody asks, by its wire path.
    refuses: Mutex<Option<String>>,
    /// The link somebody points elsewhere (`deep`) right after its target was read.
    retargets: Mutex<Option<String>>,
    /// Every folder listed and every file opened, by its wire path.
    read: Mutex<Vec<String>>,
}

crate::forward_volume_methods!(impl Volume for ListsLinksAsLinks, inner => every_other_method {
    fn as_any(&self) -> &dyn std::any::Any {
        self
    }
    fn local_path(&self) -> Option<AppPathBuf> {
        None
    }
    fn backend_kind(&self) -> BackendKind {
        BackendKind::Sftp
    }
    /// ❗ Without what only a local NTFS disk reports: a server has no other programs' streams. The sweep
    /// asks a disk that reports them about each original, through a `local_path` this one lacks, and
    /// keeps what it can't ask about.
    fn metadata_caps(&self) -> MetadataCaps {
        let caps = self.inner.metadata_caps();
        MetadataCaps {
            reports: caps.reports.without(MetadataClasses::OTHER_STREAMS),
            ..caps
        }
    }
    /// One item after another, so what a file stops comes after it.
    fn max_concurrent_ops(&self) -> usize {
        1
    }
    fn open_read_stream_for_copy<'a>(
        &'a self,
        path: &'a AppPath,
        _size: Option<u64>,
        _ask: MetadataAsk,
    ) -> Pin<Box<dyn Future<Output = Result<Box<dyn VolumeReadStream>, VolumeError>> + Send + 'a>> {
        self.open_read_stream(path)
    }
    fn list_directory_as_source<'a>(
        &'a self,
        path: &'a AppPath,
    ) -> Pin<Box<dyn Future<Output = Result<Vec<FileEntry>, VolumeError>> + Send + 'a>> {
        self.read.lock_ignore_poison().push(path.wire().into_owned());
        Box::pin(async move {
            let mut entries = self.inner.list_directory_as_source(path).await?;
            for entry in entries.iter_mut().filter(|entry| entry.is_symlink) {
                entry.is_directory = false;
            }
            // In one order everywhere, so a cell knows what went before the file that stops it.
            entries.sort_by_key(|entry| entry.path.wire().into_owned());
            Ok(entries)
        })
    }
    fn open_read_stream<'a>(
        &'a self,
        path: &'a AppPath,
    ) -> Pin<Box<dyn Future<Output = Result<Box<dyn VolumeReadStream>, VolumeError>> + Send + 'a>> {
        let asked = path.wire().into_owned();
        self.read.lock_ignore_poison().push(asked.clone());
        if self.refuses.lock_ignore_poison().take_if(|refused| *refused == asked).is_some() {
            let denied = VolumeError::PermissionDenied {
                path: asked,
                raw_os_error: None,
            };
            return Box::pin(async { Err(denied) });
        }
        self.inner.open_read_stream(path)
    }
    fn read_link_target<'a>(
        &'a self,
        path: &'a AppPath,
    ) -> Pin<Box<dyn Future<Output = Result<Option<PathBuf>, VolumeError>> + Send + 'a>> {
        if self.reads_targets {
            let retargeted = self.retargets.lock_ignore_poison().take_if(|link| *link == path.wire());
            Box::pin(async move {
                let answer = self.inner.read_link_target(path).await;
                if let Some(link) = retargeted {
                    std::fs::remove_file(&link).expect("the old link");
                    symlink("deep", &link).expect("symlink");
                }
                answer
            })
        } else {
            Box::pin(async { Err(VolumeError::NotSupported) })
        }
    }
});

/// `src/album` holds a link to `outside/target` between two files, and one in a folder of its own.
struct Rig {
    dir: TestDir,
    source: Arc<ListsLinksAsLinks>,
}

impl Rig {
    fn new(reads_targets: bool) -> Self {
        let dir = TestDir::new("moved-folder");
        write_file(&dir, "outside/target/inside.txt", b"OUTSIDE THE SELECTION");
        write_file(&dir, "src/album/a.txt", b"A");
        mkdir(&dir, "src/album/deep");
        write_file(&dir, "src/album/deep/b.txt", b"B");
        write_file(&dir, "src/album/z.txt", b"Z");
        for link in ["src/album/link", "src/album/deep/link"] {
            symlink(dir.join("outside/target"), dir.join(link)).expect("symlink");
        }
        let source = Arc::new(ListsLinksAsLinks {
            inner: Arc::new(LocalVolume::local_folder(
                "Server",
                dir.to_path_buf(),
                crate::host::testing::pane_order_host(),
            )),
            reads_targets,
            refuses: Mutex::default(),
            retargets: Mutex::default(),
            read: Mutex::default(),
        });
        Self { dir, source }
    }

    /// Moves the album onto `dest` as the app does, carrying on past an item that can't go.
    async fn move_to(&self, dest: &Arc<InMemoryVolume>) -> WriteCompleteEvent {
        let engine = TestOperations::with(|builder| builder.carrying_on_past_failures());
        let events = Arc::new(CollectorEventSink::new());
        let result = move_volumes_with_progress(
            events.clone(),
            &OperationId::from_wire("op-moved-folder-link"),
            &Arc::new(engine.new_operation_state(Duration::ZERO).carrying_on()),
            self.source.clone(),
            &crate::testing::app_paths_of(&[self.dir.join("src/album")]),
            dest.clone(),
            app_path!("/"),
            &VolumeCopyConfig {
                progress_interval_ms: 0,
                ..VolumeCopyConfig::default()
            },
        )
        .await;
        assert!(result.is_ok(), "the move goes on past the link: {result:?}");
        events.complete.lock_ignore_poison()[0].clone()
    }

    fn target_untouched_and_unread(&self) {
        assert_eq!(read(&self.dir, "outside/target/inside.txt"), b"OUTSIDE THE SELECTION");
        let read = self.source.read.lock_ignore_poison();
        assert!(
            !read
                .iter()
                .any(|path| path.contains("link") || path.contains("outside")),
            "nothing goes through the link: {read:?}"
        );
    }
}

fn is_link(dir: &Path, rel: &str) -> bool {
    std::fs::symlink_metadata(dir.join(rel)).is_ok_and(|meta| meta.file_type().is_symlink())
}

async fn files_arrived(dest: &InMemoryVolume) {
    for file in [
        app_path!("/album/a.txt"),
        app_path!("/album/deep/b.txt"),
        app_path!("/album/z.txt"),
    ] {
        assert!(dest.exists(file).await, "{file:?} arrived");
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_moved_folders_link_is_made_again_where_the_destination_holds_links() {
    let rig = Rig::new(true);
    let dest = Arc::new(
        InMemoryVolume::new("Holds links")
            .with_space_info(10_000_000, 10_000_000)
            .with_links(),
    );

    let done = rig.move_to(&dest).await;

    files_arrived(&dest).await;
    for link in [app_path!("/album/link"), app_path!("/album/deep/link")] {
        let target = dest.read_link_target(link).await.expect("a link at the destination");
        assert_eq!(target, Some(rig.dir.join("outside/target")));
    }
    assert!(!exists(&rig.dir, "src/album"), "the whole folder moved, links and all");
    assert!(done.not_transferred.is_none(), "{:?}", done.not_transferred);
    rig.target_untouched_and_unread();
}

async fn stays_and_is_listed(rig: &Rig, dest: &Arc<InMemoryVolume>) {
    let done = rig.move_to(dest).await;

    files_arrived(dest).await;
    for link in [app_path!("/album/link"), app_path!("/album/deep/link")] {
        assert!(!dest.exists(link).await);
    }
    for link in ["src/album/link", "src/album/deep/link"] {
        assert!(is_link(&rig.dir, link), "it stays, and so does its folder: {link}");
    }
    for file in ["src/album/a.txt", "src/album/deep/b.txt", "src/album/z.txt"] {
        assert!(!exists(&rig.dir, file), "{file} moved");
    }
    let listed = done.not_transferred.expect("the links are listed");
    assert_eq!(listed.files, 2, "{listed:?}");
    assert!(
        listed.items.iter().all(|item| item.path.ends_with("/link")),
        "{listed:?}"
    );
    rig.target_untouched_and_unread();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_moved_folders_link_stays_and_is_listed_where_the_destination_holds_none() {
    let rig = Rig::new(true);
    let dest = Arc::new(InMemoryVolume::new("No links").with_space_info(10_000_000, 10_000_000));
    stays_and_is_listed(&rig, &dest).await;
}

/// Nothing to make the link again from.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_moved_folders_link_stays_where_the_server_wont_say_where_it_leads() {
    let rig = Rig::new(false);
    let dest = Arc::new(
        InMemoryVolume::new("Holds links")
            .with_space_info(10_000_000, 10_000_000)
            .with_links(),
    );
    stays_and_is_listed(&rig, &dest).await;
}

fn holding_links() -> Arc<InMemoryVolume> {
    let dest = InMemoryVolume::new("Holds links").with_space_info(10_000_000, 10_000_000);
    Arc::new(dest.with_links())
}

/// What landed is the old one, so the new one is the only place it is. The old one is from another
/// day: like a file's, a link's date tells no two changes in one second apart.
#[cfg(unix)]
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_link_pointed_elsewhere_during_the_move_stays() {
    let rig = Rig::new(true);
    let link = rig.dir.join("src/album/link");
    let aged = std::process::Command::new("touch")
        .args(["-h", "-t", "202001010000"])
        .arg(&link)
        .status();
    assert!(aged.expect("touch runs").success());
    *rig.source.retargets.lock_ignore_poison() = Some(app_path_of(&link).wire().into_owned());
    let dest = holding_links();

    rig.move_to(&dest).await;

    files_arrived(&dest).await;
    let landed = dest.read_link_target(app_path!("/album/link")).await.expect("a link");
    assert_eq!(landed, Some(rig.dir.join("outside/target")));
    let kept = std::fs::read_link(&link).expect("❗ the new link stays");
    assert_eq!(kept, PathBuf::from("deep"));
}

/// Neither has anything behind it to move, and neither stops the rest.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_broken_link_and_one_to_itself_stay() {
    let rig = Rig::new(true);
    for (name, target) in [("broken", "nowhere"), ("circle", "circle")] {
        symlink(target, rig.dir.join("src/album").join(name)).expect("symlink");
    }
    let dest = holding_links();

    rig.move_to(&dest).await;

    files_arrived(&dest).await;
    assert!(!exists(&rig.dir, "src/album/a.txt"), "the rest moved");
    for name in ["broken", "circle"] {
        assert!(is_link(&rig.dir, &format!("src/album/{name}")), "{name}");
        let at = app_path_buf(&format!("/album/{name}"));
        assert!(!dest.exists(&at).await, "{name}");
    }
}

/// The album's links lead up, beside it, and nowhere at all, besides out of it.
const LINKS: [(&str, &str); 4] = [
    ("a-beside", "deep"),
    ("a-parent", ".."),
    ("a-self-folder", "."),
    ("a-up-and-over", "../../outside/target"),
];

/// A move of `src/album`, with [`LINKS`] in it, off the server to `/to`, in the history.
struct InTheHistory {
    rig: Rig,
    journaled: Journaled,
    dst: Arc<InMemoryVolume>,
}

impl InTheHistory {
    async fn new() -> Self {
        let rig = Rig::new(true);
        for (name, target) in LINKS {
            // Windows follows no link whose relative target is spelled with `/`.
            let spelled = target.replace('/', std::path::MAIN_SEPARATOR_STR);
            symlink(spelled, rig.dir.join("src/album").join(name)).expect("symlink");
        }
        let dst = Arc::new(
            InMemoryVolume::new("dst")
                .with_space_info(10_000_000, 10_000_000)
                .with_links(),
        );
        dst.create_directory(app_path!("/to")).await.expect("a folder");
        let journaled = Journaled::new();
        let volumes = journaled.engine.volumes();
        volumes.register(&test_volume_id("src"), rig.source.clone() as Arc<dyn Volume>);
        volumes.register(&test_volume_id("dst"), dst.clone() as Arc<dyn Volume>);
        Self { rig, journaled, dst }
    }

    async fn move_it(&self) -> OperationId {
        let route = Route {
            is_move: true,
            from: "src",
            to: "dst",
        };
        let picked = crate::testing::app_paths_of(&[self.rig.dir.join("src/album")]);
        let sink = self.journaled.keeping_rows();
        self.journaled
            .transfer(route, picked, app_path!("/to"), ConflictResolution::Stop, sink)
            .await
    }

    /// The same move, stopped at `m.txt`, which the server won't open the first time: what comes
    /// before it by name is in both places.
    async fn stopped_halfway(&self) -> OperationId {
        let refused = self.rig.dir.join("src/album/m.txt");
        write_file(&self.rig.dir, "src/album/m.txt", b"M");
        *self.rig.source.refuses.lock_ignore_poison() = Some(app_path_of(&refused).wire().into_owned());
        let first = self.move_it().await;
        for (name, _) in LINKS {
            let both = (self.is_home(name), self.landed(name).await.is_some());
            let errors = self.journaled.events.errors.lock_ignore_poison();
            assert_eq!(both, (true, true), "{name} is in both: {errors:?}");
        }
        first
    }

    fn is_home(&self, name: &str) -> bool {
        is_link(&self.rig.dir, &format!("src/album/{name}"))
    }

    async fn landed(&self, name: &str) -> Option<PathBuf> {
        let at = app_path_buf(&format!("/to/album/{name}"));
        self.dst.read_link_target(&at).await.ok().flatten()
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn links_up_and_around_move_as_they_are_and_an_undo_brings_them_home() {
    let moved = InTheHistory::new().await;
    let id = moved.move_it().await;

    for (name, target) in LINKS {
        assert_eq!(moved.landed(name).await, Some(PathBuf::from(target)), "{name}");
    }
    assert!(!exists(&moved.rig.dir, "src/album"), "all of it moved");
    moved.rig.target_untouched_and_unread();

    let undo = moved.journaled.undo(&id).await;

    for (name, target) in LINKS {
        let home = moved.rig.dir.join("src/album").join(name);
        let back = std::fs::read_link(&home).expect("a link again");
        assert_eq!(back, PathBuf::from(target), "{name}: {undo:?}");
    }
    assert_eq!(read(&moved.rig.dir, "src/album/deep/b.txt"), b"B");
    assert!(!stands(&moved.dst, "/to/album").await, "{undo:?}");
    assert_eq!(
        read(&moved.rig.dir, "outside/target/inside.txt"),
        b"OUTSIDE THE SELECTION"
    );
}

/// The policy is to ask, and nobody answers here: a question about a link that's the same on both
/// sides would keep the move waiting.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_rest_of_a_stopped_move_takes_the_links_that_landed_already() {
    let moved = InTheHistory::new().await;
    let first = moved.stopped_halfway().await;

    let (id, done) = moved.journaled.retry(&first).await;

    assert!(!exists(&moved.rig.dir, "src/album"), "all of it moved: {done:?}");
    for (name, target) in LINKS {
        assert_eq!(moved.landed(name).await, Some(PathBuf::from(target)), "{name}");
    }
    assert_eq!((done.files_skipped, done.files_brought_before), (0, 0), "{done:?}");
    moved.rig.target_untouched_and_unread();

    let undo = moved.journaled.undo(&id).await;

    for (name, _) in LINKS {
        assert!(moved.is_home(name), "{name}: {undo:?}");
        assert!(moved.landed(name).await.is_none(), "{name}: {undo:?}");
    }
}

/// Both links stay: the one at the destination leads elsewhere by now.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_landed_link_that_leads_elsewhere_by_now_is_a_clash() {
    let moved = InTheHistory::new().await;
    let first = moved.stopped_halfway().await;
    let changed = app_path!("/to/album/a-parent");
    moved.dst.delete(changed).await.expect("delete");
    (moved.dst.create_symlink(changed, Path::new("elsewhere")).await).expect("symlink");

    let id = moved.journaled.engine.retry_failed_operation(&first).await;
    assert!(matches!(id, Ok(crate::RetryOutcome::Started { .. })), "{id:?}");
    let events = &moved.journaled.events;
    wait_until_async(Duration::from_secs(5), "it asks about the changed one", || {
        !events.conflicts.lock_ignore_poison().is_empty()
    })
    .await;

    let asked = events.conflicts.lock_ignore_poison()[0].source_path.clone();
    assert!(asked.ends_with("/a-parent"), "{asked}");
    assert!(moved.is_home("a-parent"));
    assert_eq!(moved.landed("a-parent").await, Some(PathBuf::from("elsewhere")));
}
