//! What a full rescan may delete. A row its listing didn't mention is only gone when
//! the listing was whole and the drive was still there after it; and once deletes went
//! out, a drive that leaves makes the index one to rebuild.

use std::sync::Arc;

use super::*;
use crate::indexing::deletes;
use crate::indexing::host::volumes::{
    FakeVolumeProvider, MountIdentity, TestProviderGuard, VolumeProvider, install_for_test,
};

const DRIVE: MountIdentity = MountIdentity::from_raw(0x0DE1_E7E6);
const DRIVE_MOUNT_POINT: &str = "/Volumes/cmdr-full-rescan-gate-test";

/// `one/two` and `kept.txt` under a root, with `gone.txt` beside them in the index only,
/// on a drive that is mounted.
struct Rescan {
    h: Harness,
    root: tempfile::TempDir,
    volume_id: cmdr_fs::volume::VolumeId,
    provider: Arc<FakeVolumeProvider>,
    _installed: TestProviderGuard,
    _serialized: std::sync::MutexGuard<'static, ()>,
}

impl Rescan {
    fn of(volume: &str) -> Self {
        let serialized = crate::indexing::handle::test_lock();
        let provider = FakeVolumeProvider::shared();
        provider.mount(DRIVE_MOUNT_POINT, DRIVE);
        let installed = install_for_test(Arc::clone(&provider) as Arc<dyn VolumeProvider>);
        let volume_id = test_volume_id(volume);
        deletes::forget(&volume_id);
        let h = setup();
        let root = tree_root();
        ensure_path_in_db(&h, &norm(root.path()));
        std::fs::create_dir_all(root.path().join("one/two")).unwrap();
        std::fs::write(root.path().join("kept.txt"), b"kept").unwrap();
        run_reconcile(&h, root.path(), false).expect("the first pass fills the index");
        Self {
            h,
            root,
            volume_id,
            provider,
            _installed: installed,
            _serialized: serialized,
        }
    }

    fn with_a_row_for_a_file_that_is_gone(self) -> Self {
        let root_id = resolve(&self.h, self.root.path()).unwrap();
        insert_child(&self.h, root_id, "gone.txt", false, Some(5));
        self
    }

    /// Rescan, letting `on_read` look at each folder's listing (and change it, or the
    /// drive) before the walk gets it.
    fn run(
        &self,
        on_read: impl Fn(&Path, &mut Listing, &FakeVolumeProvider) + Send + Sync + 'static,
    ) -> Result<ScanSummary, ScanError> {
        let work = VolumeWork::for_test_on(&self.volume_id, DRIVE);
        let provider = Arc::clone(&self.provider);
        let read = move |path: &Path| {
            let mut listing = reconciler::read_fs_children(path, &IndexPathSpace::root())?;
            on_read(path, &mut listing, &provider);
            Some(listing)
        };
        let tools = WalkTools {
            reader: GuardedReader::with_read_fn(LOCAL_LIST_TIMEOUT, Arc::new(read), work.clone()),
            budget: CostBudget::production(),
        };
        let progress = ScanProgress::new();
        let result = run_local_reconcile(
            self.root.path(),
            &IndexPathSpace::root(),
            &self.h.writer,
            &progress,
            &work,
            tools,
        );
        self.h.writer.flush_blocking().unwrap();
        result
    }

    fn still_indexed(&self, name: &str) -> bool {
        resolve(&self.h, &self.root.path().join(name)).is_some()
    }

    fn is_marked_for_a_rebuild(&self) -> bool {
        IndexStore::get_meta(&conn(&self.h), store::INDEX_NEEDS_REBUILD_KEY)
            .unwrap()
            .is_some()
    }
}

/// The drive goes away once `two`, the last folder of the walk, has been read.
fn leave_at_the_last_folder(path: &Path, _: &mut Listing, provider: &FakeVolumeProvider) {
    if path.ends_with("two") {
        provider.mark_unmounted(DRIVE_MOUNT_POINT);
    }
}

/// The control for the two below: a whole listing on a drive that's there does reap.
#[test]
fn a_whole_listing_reaps_the_row_of_a_file_that_is_gone() {
    let rescan = Rescan::of("full-gate-control").with_a_row_for_a_file_that_is_gone();
    rescan.run(|_, _, _| {}).expect("the rescan completes");
    assert!(!rescan.still_indexed("gone.txt"));
    assert!(!rescan.is_marked_for_a_rebuild());
}

#[test]
fn a_listing_that_came_back_short_reaps_nothing() {
    let rescan = Rescan::of("full-gate-short").with_a_row_for_a_file_that_is_gone();
    rescan
        .run(|_, listing, _| listing.complete = false)
        .expect("the rescan completes");
    assert!(rescan.still_indexed("gone.txt"), "nobody saw the folder without it");
}

#[test]
fn a_rescan_whose_drive_left_reaps_nothing() {
    let rescan = Rescan::of("full-gate-left").with_a_row_for_a_file_that_is_gone();
    let result = rescan.run(|_, _, provider| {
        provider.mark_unmounted(DRIVE_MOUNT_POINT);
    });
    assert!(
        matches!(result, Err(ScanError::RootUnlistable)),
        "and claims no completion"
    );
    assert!(rescan.still_indexed("gone.txt"));
    assert!(
        !rescan.is_marked_for_a_rebuild(),
        "nothing was deleted, so nothing is in doubt"
    );
}

/// The deletes a rescan sent before its drive left can't be taken back or trusted. That
/// a folder below still listed in between says nothing about them: only the drive's own
/// root listing does.
#[test]
fn a_drive_that_leaves_after_the_deletes_went_out_needs_a_rebuild() {
    let rescan = Rescan::of("full-gate-left-late").with_a_row_for_a_file_that_is_gone();
    let _ = rescan.run(leave_at_the_last_folder);
    assert!(!rescan.still_indexed("gone.txt"), "precondition: the delete went out");
    assert!(rescan.is_marked_for_a_rebuild());
}

#[test]
fn a_drive_that_leaves_with_nothing_deleted_needs_no_rebuild() {
    let rescan = Rescan::of("full-gate-left-clean");
    let _ = rescan.run(leave_at_the_last_folder);
    assert!(!rescan.is_marked_for_a_rebuild());
}
