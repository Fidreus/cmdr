//! A rescan whose own folder is gone (#2020): macOS drops events in a burst, and the
//! removal of the deleted tree's root can be one of them. The rescans the burst queued
//! are then the only thing left that can notice.
//!
//! Each "reaps" case has its "keeps" twin: a drive that left, a folder nobody may read,
//! and a volume renamed away all fail a listing too, and none of them is a deletion.

use super::*;
use crate::indexing::host::volumes::{FakeVolumeProvider, MountIdentity, VolumeProvider, install_for_test};
use crate::indexing::paths::app_text::native_text;
use cmdr_fs::testing::{test_volume_id, wait_until};
use std::sync::Arc;

/// `projects/doomed/deps/pkg/index.js` beside `projects/kept/a.txt`, on disk and indexed.
struct Indexed {
    base: tempfile::TempDir,
    space: IndexPathSpace,
    work: VolumeWork,
    writer: IndexWriter,
    conn: Connection,
    _db_dir: tempfile::TempDir,
}

impl Indexed {
    fn new(space_for: impl FnOnce(&Path) -> IndexPathSpace, work: VolumeWork) -> Self {
        let base = non_excluded_tempdir();
        let projects = base.path().join("projects");
        std::fs::create_dir_all(projects.join("doomed/deps/pkg")).unwrap();
        std::fs::create_dir_all(projects.join("kept")).unwrap();
        std::fs::write(projects.join("doomed/deps/pkg/index.js"), "x").unwrap();
        std::fs::write(projects.join("kept/a.txt"), "x").unwrap();

        let (writer, db_dir, conn) = setup_test_writer();
        let space = space_for(base.path());
        if space.is_boot_disk() {
            ensure_path_in_db(&writer.db_path(), &native_text(base.path()), &writer);
        }
        reconcile_subtree(base.path(), &space, &conn, &writer, &work, None).expect("index the tree");
        writer.flush_blocking().unwrap();
        let indexed = Self {
            base,
            space,
            work,
            writer,
            conn,
            _db_dir: db_dir,
        };
        assert!(
            indexed.holds("projects/doomed/deps/pkg/index.js"),
            "precondition: indexed"
        );
        indexed
    }

    fn on_the_boot_disk() -> Self {
        Self::new(|_| IndexPathSpace::root(), VolumeWork::for_test(&root_volume_id()))
    }

    fn path(&self, relative: &str) -> PathBuf {
        self.base.path().join(relative)
    }

    fn holds(&self, relative: &str) -> bool {
        let absolute = self.space.absolute(&native_text(&self.path(relative)));
        self.space.resolve_abs(&self.conn, &absolute).unwrap().is_some()
    }

    /// Run the queue over `anchor`, the way a burst's rescan does.
    fn rescan(&self, anchor: &str) {
        let mut reconciler = EventReconciler::new_for(
            self.work.volume_id().clone(),
            self.space.clone(),
            self.work.child(crate::indexing::hold::HoldKind::LiveLoop),
        );
        reconciler.switch_to_live();
        reconciler.disable_rescan_throttle_for_test();
        reconciler.queue_must_scan_sub_dirs(self.path(anchor), &self.writer);
        wait_until(Duration::from_secs(30), "the rescan queue to drain", || {
            !reconciler.is_rescan_active_for_test() && reconciler.pending_rescans_snapshot().is_empty()
        });
        self.writer.flush_blocking().unwrap();
    }
}

/// The field case: only a rescan deep inside the deleted tree is left to notice, and the
/// whole tree goes, up to the last folder that's still there.
#[test]
fn a_rescan_whose_folder_is_gone_takes_the_whole_deleted_tree() {
    let tree = Indexed::on_the_boot_disk();
    cmdr_fs::dir_read::remove_dir_all(tree.path("projects/doomed")).unwrap();
    tree.rescan("projects/doomed/deps/pkg");

    assert!(!tree.holds("projects/doomed"), "the deleted tree is still listed");
    assert!(tree.holds("projects/kept/a.txt"), "what's beside it stays");
    tree.writer.shutdown();
}

/// The anchor itself needn't be indexed for what's above it to be stale.
#[test]
fn a_rescan_of_an_unindexed_folder_still_notices_the_deleted_tree_above_it() {
    let tree = Indexed::on_the_boot_disk();
    cmdr_fs::dir_read::remove_dir_all(tree.path("projects/doomed")).unwrap();
    tree.rescan("projects/doomed/new/never-indexed");

    assert!(!tree.holds("projects/doomed"));
    assert!(tree.holds("projects/kept/a.txt"));
    tree.writer.shutdown();
}

/// ❗ An unplugged drive can leave its empty mount folder behind, which lists fine and
/// holds nothing. Its files are not deleted.
#[test]
fn a_drive_that_left_keeps_every_row() {
    const DRIVE: MountIdentity = MountIdentity::from_raw(0x2020_D15C);
    let _serialized = crate::indexing::handle::test_lock();
    let volume_id = test_volume_id("vanished-root-drive-left");
    let provider = FakeVolumeProvider::shared();
    provider.mount("/Volumes/cmdr-vanished-root-test", DRIVE);
    let _installed = install_for_test(Arc::clone(&provider) as Arc<dyn VolumeProvider>);
    let tree = Indexed::new(
        |root| IndexPathSpace::mount_rooted(native_text(root).into_owned()),
        VolumeWork::for_test_on(&volume_id, DRIVE),
    );
    cmdr_fs::dir_read::remove_dir_all(tree.path("projects")).unwrap();
    provider.mark_unmounted("/Volumes/cmdr-vanished-root-test");
    tree.rescan("projects/doomed/deps");

    assert!(tree.holds("projects/doomed/deps/pkg/index.js"));
    assert!(tree.holds("projects/kept/a.txt"));
    tree.writer.shutdown();
}

/// A renamed volume leaves nothing at its old root, which says nothing about its files.
#[test]
fn a_volume_whose_root_is_gone_keeps_every_row() {
    let volume_id = test_volume_id("vanished-root-renamed");
    let tree = Indexed::new(
        |root| IndexPathSpace::mount_rooted(native_text(root).into_owned()),
        VolumeWork::for_test(&volume_id),
    );
    let elsewhere = non_excluded_tempdir();
    std::fs::rename(tree.base.path(), elsewhere.path().join("renamed")).unwrap();
    tree.rescan("projects/doomed/deps");

    assert!(tree.holds("projects/doomed/deps/pkg/index.js"));
    tree.writer.shutdown();
}

/// ❗ "You may not look" is not "it's gone", for the folder itself and for one above it.
#[cfg(unix)]
#[test]
fn a_folder_cmdr_may_not_read_keeps_every_row() {
    use std::os::unix::fs::PermissionsExt;
    let set_mode = |path: &Path, mode| std::fs::set_permissions(path, std::fs::Permissions::from_mode(mode)).unwrap();
    for locked in ["projects/doomed/deps", "projects/doomed", "projects"] {
        let tree = Indexed::on_the_boot_disk();
        set_mode(&tree.path(locked), 0o000);
        tree.rescan("projects/doomed/deps");
        set_mode(&tree.path(locked), 0o755);
        assert!(
            tree.holds("projects/doomed/deps/pkg/index.js"),
            "{locked} was only locked"
        );
        tree.writer.shutdown();
    }
}

/// A folder that can be entered but not listed can't confirm that a child is gone.
#[cfg(unix)]
#[test]
fn a_parent_that_will_not_list_confirms_nothing() {
    use std::os::unix::fs::PermissionsExt;
    let set_mode = |path: &Path, mode| std::fs::set_permissions(path, std::fs::Permissions::from_mode(mode)).unwrap();
    let tree = Indexed::on_the_boot_disk();
    cmdr_fs::dir_read::remove_dir_all(tree.path("projects/doomed")).unwrap();
    set_mode(&tree.path("projects"), 0o311);
    tree.rescan("projects/doomed/deps");
    set_mode(&tree.path("projects"), 0o755);

    assert!(tree.holds("projects/doomed"), "nobody saw the parent without it");
    tree.writer.shutdown();
}

/// ❗ A folder renamed while its rescan waits: the live loop's move can land between the
/// drain's look and the writer's turn. The row then names the folder under its NEW name,
/// so the delete has to find it still at the old one.
#[test]
fn a_folder_renamed_before_the_delete_lands_keeps_its_rows() {
    let tree = Indexed::on_the_boot_disk();
    let at = |relative: &str| {
        let absolute = tree.space.absolute(&native_text(&tree.path(relative)));
        tree.space.resolve_abs(&tree.conn, &absolute).unwrap()
    };
    let doomed = at("projects/doomed").unwrap();
    let projects = at("projects").unwrap();
    // A read from before the move, which is what the drain can be holding.
    let before = IndexStore::open_read_connection(&tree.writer.db_path()).unwrap();
    before.execute_batch("BEGIN").unwrap();
    IndexStore::get_entry_by_id(&before, doomed).unwrap();

    std::fs::rename(tree.path("projects/doomed"), tree.path("projects/moved")).unwrap();
    tree.writer
        .send(WriteMessage::MoveEntryV2 {
            entry_id: doomed,
            new_parent_id: projects,
            new_name: "moved".to_string(),
        })
        .unwrap();
    tree.writer.flush_blocking().unwrap();
    rescan::vanished::reap_a_vanished_root(
        &tree.path("projects/doomed/deps"),
        &tree.space,
        &before,
        &tree.writer,
        &tree.work,
    );
    tree.writer.flush_blocking().unwrap();

    assert!(tree.holds("projects/moved/deps/pkg/index.js"), "it was only renamed");
    tree.writer.shutdown();
}

/// ❗ `mv projects old && mkdir projects`: the new folder lacks everything the old one
/// had, and all of it is still on disk. The rename moves those rows, so they must be there.
#[cfg(unix)]
#[test]
fn a_folder_swapped_for_a_new_one_keeps_the_old_ones_rows() {
    let tree = Indexed::on_the_boot_disk();
    std::fs::rename(tree.path("projects"), tree.path("old")).unwrap();
    std::fs::create_dir(tree.path("projects")).unwrap();
    tree.rescan("projects/doomed/deps");

    assert!(tree.holds("projects/doomed/deps/pkg/index.js"));
    tree.writer.shutdown();
}

/// The tree's own removal event can still turn up, more than once, around the rescan that
/// noticed. It's taken off its parents' sizes once.
#[test]
fn a_tree_reported_gone_three_times_leaves_its_parents_sizes_once() {
    let tree = Indexed::on_the_boot_disk();
    let projects = tree.space.absolute(&native_text(&tree.path("projects")));
    let files_in_projects = || {
        let id = tree.space.resolve_abs(&tree.conn, &projects).unwrap().unwrap();
        let stats = IndexStore::get_dir_stats_by_id(&tree.conn, id).unwrap().unwrap();
        (stats.recursive_file_count, stats.recursive_dir_count)
    };
    assert_eq!(files_in_projects(), (2, 4), "precondition");
    let before = IndexStore::open_read_connection(&tree.writer.db_path()).unwrap();
    before.execute_batch("BEGIN").unwrap();
    tree.space.resolve_abs(&before, &projects).unwrap();
    cmdr_fs::dir_read::remove_dir_all(tree.path("projects/doomed")).unwrap();

    // Both look before either delete lands, as the drain and the live loop can.
    let mut live = EventReconciler::new();
    live.switch_to_live();
    let gone = make_event(&format!("{projects}/doomed"), 1, removed_dir_flags());
    live.process_live_event(&gone, &before, &tree.writer, &mut HashSet::new());
    live.flush_deletes(&tree.writer);
    let anchor = tree.path("projects/doomed/deps");
    rescan::vanished::reap_a_vanished_root(&anchor, &tree.space, &before, &tree.writer, &tree.work);
    live.process_live_event(&gone, &before, &tree.writer, &mut HashSet::new());
    live.flush_deletes(&tree.writer);
    tree.writer.flush_blocking().unwrap();

    assert_eq!(files_in_projects(), (1, 1), "`kept` and its file are what's left");
    tree.writer.shutdown();
}

/// A folder made again between the two looks at the disk is there, so its row stays.
#[test]
fn a_folder_made_again_while_the_rescan_looks_keeps_its_row() {
    let tree = Indexed::on_the_boot_disk();
    cmdr_fs::dir_read::remove_dir_all(tree.path("projects/doomed")).unwrap();
    let gate = rescan::gate::GateHandle::arm(&tree.path("projects/doomed"));
    let again = tree.path("projects/doomed");
    std::thread::scope(|threads| {
        threads.spawn(|| {
            assert!(gate.wait_until_held(Duration::from_secs(10)), "the drain finds it gone");
            std::fs::create_dir(&again).unwrap();
            gate.open();
        });
        tree.rescan("projects/doomed/deps");
    });

    assert!(tree.holds("projects/doomed"));
    tree.writer.shutdown();
}

/// A walk stopped by its volume's teardown decides nothing more.
#[test]
fn a_stopped_walk_takes_nothing_out() {
    let tree = Indexed::on_the_boot_disk();
    cmdr_fs::dir_read::remove_dir_all(tree.path("projects/doomed")).unwrap();
    tree.work.cancel.cancel();
    tree.rescan("projects/doomed/deps");

    assert!(tree.holds("projects/doomed"));
    tree.writer.shutdown();
}
