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
use cmdr_fs::testing::{TestDir, symlink};
use cmdr_fs::volume::{BackendKind, InMemoryVolume, Volume, VolumeError, VolumeReadStream};
use cmdr_local::LocalVolume;
use cmdr_operation_log::types::OperationId;

use super::move_cross::move_volumes_with_progress;
use super::rename_merge_test_support::{exists, mkdir, read, write_file};
use crate::event_sinks::CollectorEventSink;
use crate::testing::TestOperations;
use crate::types::{VolumeCopyConfig, WriteCompleteEvent};

/// A real folder that lists a link as only a link, whatever it leads to.
struct ListsLinksAsLinks {
    inner: Arc<LocalVolume>,
    reads_targets: bool,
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
            Ok(entries)
        })
    }
    fn open_read_stream<'a>(
        &'a self,
        path: &'a AppPath,
    ) -> Pin<Box<dyn Future<Output = Result<Box<dyn VolumeReadStream>, VolumeError>> + Send + 'a>> {
        self.read.lock_ignore_poison().push(path.wire().into_owned());
        self.inner.open_read_stream(path)
    }
    fn read_link_target<'a>(
        &'a self,
        path: &'a AppPath,
    ) -> Pin<Box<dyn Future<Output = Result<Option<PathBuf>, VolumeError>> + Send + 'a>> {
        if self.reads_targets {
            self.inner.read_link_target(path)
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
        let done = events.complete.lock_ignore_poison()[0].clone();
        done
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
