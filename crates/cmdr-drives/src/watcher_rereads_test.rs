//! A watch re-reads one folder one read at a time, with one more once something asked meanwhile. ❗ In the app
//! each read held a runtime worker for as long as a huge folder takes, so a burst of them held up everything.

use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

use cmdr_fs::app_path::{AppPath, AppPathBuf};
use cmdr_fs::entry::FileEntry;
use cmdr_fs::testing::{test_volume_id, unique_test_id, wait_until_async};
use cmdr_fs::volume::{ListingProgress, Volume, VolumeError};
use cmdr_listing::testing::{TestListing, TestListingGuard};
use tokio::sync::Semaphore;

use super::watcher::ListingChange;
use crate::testing::{TestVolumeRegistration, watches};

const WITHIN: Duration = Duration::from_secs(30);

/// An empty folder whose every read waits for the test to let it through.
struct HeldFolder {
    let_through: Semaphore,
    started: AtomicUsize,
    ended: AtomicUsize,
}

impl Volume for HeldFolder {
    cmdr_fs::plain_volume_answers!(plain =>
        delete_directory, resolved_path, backend_kind, links_land_last, listings_end_early, node_identity,
        reached_node, supports_local_fs_access, tells_links_apart, undecided_folder, unlisted_files, flush_writes,
        unknown_length_files, create_directory_errors_on_existing_dir,
    );
    fn name(&self) -> &str {
        "held"
    }
    fn root(&self) -> &AppPath {
        AppPath::from_normalized("/").expect("a canonical literal")
    }
    fn as_any(&self) -> &dyn std::any::Any {
        self
    }
    fn list_directory<'a>(
        &'a self,
        _path: &'a AppPath,
        _on_progress: Option<&'a (dyn Fn(ListingProgress) + Sync)>,
    ) -> Pin<Box<dyn Future<Output = Result<Vec<FileEntry>, VolumeError>> + Send + 'a>> {
        Box::pin(async {
            self.started.fetch_add(1, Ordering::SeqCst);
            self.let_through.acquire().await.expect("it stays open").forget();
            self.ended.fetch_add(1, Ordering::SeqCst);
            Ok(Vec::new())
        })
    }
    fn get_metadata<'a>(
        &'a self,
        _path: &'a AppPath,
    ) -> Pin<Box<dyn Future<Output = Result<FileEntry, VolumeError>> + Send + 'a>> {
        Box::pin(async { Err(VolumeError::NotSupported) })
    }
    fn exists<'a>(&'a self, _path: &'a AppPath) -> Pin<Box<dyn Future<Output = bool> + Send + 'a>> {
        Box::pin(async { true })
    }
    fn is_directory<'a>(
        &'a self,
        _path: &'a AppPath,
    ) -> Pin<Box<dyn Future<Output = Result<bool, VolumeError>> + Send + 'a>> {
        Box::pin(async { Ok(true) })
    }
}

struct Rig {
    folder: Arc<HeldFolder>,
    id: String,
    path: AppPathBuf,
    _registered: TestVolumeRegistration,
}

impl Rig {
    fn new() -> Self {
        let folder = Arc::new(HeldFolder {
            let_through: Semaphore::new(0),
            started: AtomicUsize::new(0),
            ended: AtomicUsize::new(0),
        });
        let id = unique_test_id("held-folder");
        let volume = Arc::clone(&folder) as Arc<dyn Volume>;
        Self {
            _registered: TestVolumeRegistration::install(&test_volume_id(&id), volume),
            path: cmdr_fs::testing::app_path_of_wire(&format!("/{id}")),
            id,
            folder,
        }
    }

    fn pane(&self) -> TestListingGuard {
        TestListing::new()
            .volume(&self.id)
            .path(&*self.path.wire())
            .insert(crate::testing::listings(), "held-folder")
    }

    fn started(&self) -> usize {
        self.folder.started.load(Ordering::SeqCst)
    }

    async fn reads(&self, count: usize) {
        wait_until_async(WITHIN, "the read to start", || self.started() >= count).await;
    }

    async fn ends(&self, count: usize) {
        self.folder.let_through.add_permits(1);
        wait_until_async(WITHIN, "the read to end", || {
            self.folder.ended.load(Ordering::SeqCst) == count
        })
        .await;
    }
}

/// A burst too big to classify, as a move of many files sends one every debounce window.
fn burst(pane: &TestListingGuard) {
    watches().handle_directory_change_incremental(pane.id(), vec![ListingChange::Rescan]);
}

#[tokio::test]
async fn bursts_during_a_read_cost_one_more_read_once_it_is_through() {
    let rig = Rig::new();
    let pane = rig.pane();
    burst(&pane);
    rig.reads(1).await;
    for _ in 0..20 {
        burst(&pane);
    }

    rig.ends(1).await;
    rig.reads(2).await;
    rig.ends(2).await;

    wait_until_async(WITHIN, "the folder to be free again", || {
        !watches().is_rereading(&rig.path)
    })
    .await;
    assert_eq!(rig.started(), 2, "❗ twenty bursts, one more read");
    burst(&pane);
    rig.reads(3).await;
    rig.ends(3).await;
}

#[tokio::test]
async fn two_panes_on_one_folder_take_turns() {
    let rig = Rig::new();
    let (left, right) = (rig.pane(), rig.pane());
    burst(&left);
    rig.reads(1).await;
    burst(&right);
    burst(&left);

    for read in 1..=3 {
        rig.reads(read).await;
        assert_eq!(rig.started(), read, "❗ one at a time");
        rig.ends(read).await;
    }
    wait_until_async(WITHIN, "both to be through", || !watches().is_rereading(&rig.path)).await;
    assert_eq!(rig.started(), 3, "each pane was read again");
}

/// ❗ A read on a mount that died may never come back.
#[tokio::test]
async fn a_pane_opened_after_a_stuck_one_closed_does_not_wait_for_it() {
    let rig = Rig::new();
    let stuck = rig.pane();
    burst(&stuck);
    rig.reads(1).await;
    drop(stuck);

    let pane = rig.pane();
    burst(&pane);

    rig.reads(2).await;
    rig.folder.let_through.add_permits(2);
    wait_until_async(WITHIN, "it to be through", || !watches().is_rereading(&rig.path)).await;
}

/// The person's own ⌘R reads now, whatever a watch is at.
#[tokio::test]
async fn a_persons_refresh_waits_for_no_watch() {
    let rig = Rig::new();
    let pane = rig.pane();
    burst(&pane);
    rig.reads(1).await;

    let refresh = watches().handle_directory_change(pane.id());
    let both = async {
        rig.reads(2).await;
        rig.folder.let_through.add_permits(2);
    };
    tokio::join!(refresh, both);
}
