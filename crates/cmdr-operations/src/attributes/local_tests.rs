//! A Change attributes walk on the real local disk (a `TestDir`), as its owner, so it runs
//! unprivileged: a tree changed and undone, and on macOS a Locked file chmodded in one change
//! (the volume unlocks, chmods, and locks again).

use cmdr_fs::volume::root_volume_id;
use std::os::unix::fs::PermissionsExt as _;
use std::path::Path;
use std::sync::Arc;

use cmdr_fs::ignore_poison::IgnorePoison;
use cmdr_fs::metadata::BitChange;
use cmdr_fs::testing::TestDir;
use cmdr_operation_log::types::{Initiator, OperationId};

use super::AttributesConfig;
use super::AttributesInside::Both;
use super::test_support::{config, mode_change, settled};
use crate::event_sinks::CollectorEventSink;
use crate::testing::{TestOperationLog, TestOperations, app_path_of};

struct Local {
    engine: TestOperations,
    log: TestOperationLog,
    tmp: TestDir,
}

impl Local {
    fn new() -> Self {
        let log = TestOperationLog::opened("attributes-local");
        let engine = TestOperations::journaling_into(&log);
        engine
            .volumes()
            .register(&root_volume_id(), crate::host::testing::scratch_disk_root());
        Self {
            engine,
            log,
            tmp: TestDir::new("attributes_local"),
        }
    }

    async fn run(&self, source: &Path, config: AttributesConfig) -> OperationId {
        let events = Arc::new(CollectorEventSink::new());
        let started = self
            .engine
            .start_change_attributes(
                Arc::clone(&events) as _,
                root_volume_id(),
                vec![app_path_of(source)],
                config,
                Initiator::User,
            )
            .await
            .expect("the change starts");
        settled(&events).await;
        assert!(events.errors.lock_ignore_poison().is_empty(), "{:?}", events.errors);
        OperationId::from_wire(&started.operation_id)
    }
}

fn mode(path: &Path) -> u32 {
    std::fs::symlink_metadata(path).expect("there").permissions().mode() & 0o7777
}

fn set_mode(path: &Path, mode: u32) {
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(mode)).expect("chmod");
}

/// `go-rwx` on a real tree, then the undo: every item back to its own mode.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_real_tree_changes_and_the_undo_puts_it_back() {
    let local = Local::new();
    let tree = local.tmp.join("tree");
    std::fs::create_dir_all(tree.join("sub")).expect("folders");
    std::fs::write(tree.join("a.txt"), b"a").expect("a file");
    std::fs::write(tree.join("sub/b.txt"), b"b").expect("a file");
    set_mode(&tree.join("a.txt"), 0o664);
    set_mode(&tree.join("sub/b.txt"), 0o640);
    set_mode(&tree.join("sub"), 0o775);
    set_mode(&tree, 0o755);

    let id = local
        .run(&tree, config(mode_change(0o077, BitChange::Off), Some(Both)))
        .await;

    assert_eq!(
        [
            mode(&tree),
            mode(&tree.join("sub")),
            mode(&tree.join("a.txt")),
            mode(&tree.join("sub/b.txt"))
        ],
        [0o700, 0o700, 0o600, 0o600]
    );

    local.log.writer().flush_blocking().expect("the journal flushes");
    let undo = local
        .engine
        .undo_operations(&[id], Initiator::User, Arc::new(CollectorEventSink::new()) as _)
        .await;

    assert_eq!((undo.restored, undo.skipped), (4, 0), "{undo:?}");
    assert_eq!(
        [
            mode(&tree),
            mode(&tree.join("sub")),
            mode(&tree.join("a.txt")),
            mode(&tree.join("sub/b.txt"))
        ],
        [0o755, 0o775, 0o664, 0o640]
    );
}

/// A Locked file takes a mode change in one go, and stays Locked.
#[cfg(target_os = "macos")]
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_locked_file_takes_a_mode_change_and_stays_locked() {
    use std::os::macos::fs::MetadataExt as _;

    /// `UF_IMMUTABLE`, the Finder's Locked.
    const LOCKED: u32 = 0x2;
    fn set_flags(path: &Path, flags: u32) {
        let c_path = std::ffi::CString::new(path.as_os_str().as_encoded_bytes()).expect("no NUL");
        // SAFETY: `c_path` is NUL-terminated and outlives the call.
        let status = unsafe { libc::chflags(c_path.as_ptr(), flags) };
        assert_eq!(status, 0, "chflags");
    }

    let local = Local::new();
    let file = local.tmp.join("locked.txt");
    std::fs::write(&file, b"x").expect("a file");
    set_mode(&file, 0o644);
    set_flags(&file, LOCKED);

    local.run(&file, config(mode_change(0o020, BitChange::On), None)).await;

    let flags = std::fs::symlink_metadata(&file).expect("there").st_flags();
    // Unlock before asserting, so the TestDir can go whatever the outcome.
    set_flags(&file, 0);
    assert_eq!(mode(&file), 0o664);
    assert_ne!(flags & LOCKED, 0, "still Locked");
}
