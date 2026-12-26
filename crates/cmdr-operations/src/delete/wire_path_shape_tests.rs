//! What a delete does TODAY with a source path shaped in ways a listing row never
//! is: a trailing `/` on a symlink to a folder, and a `..` that crosses a symlink.
//! The starts take app paths, and the app's command edge reads wire text with `from_wire`,
//! which drops a trailing `/` and refuses a `..`; the cells hand each shape over at the
//! native row door instead, its text as sent, through both engines (the local one for the
//! boot disk, the volume one for any other volume id). A trailing `/` names the link; a
//! `..` has no typed spelling at all, so no engine ever sees one.
#![cfg(unix)] // POSIX symlinks and the OS's own `..` resolution through one.

use cmdr_fs::app_path::AppPathBuf;
use cmdr_fs::testing::test_volume_id;
use cmdr_fs::volume::VolumeId;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use super::super::OperationEventSink;
use super::super::event_sinks::CollectorEventSink;
use super::super::testing::TestOperations;
use super::super::types::WriteOperationConfig;
use cmdr_fs::ignore_poison::IgnorePoison;
use cmdr_fs::testing::{TestDir, wait_until_async};
use cmdr_fs::volume::Volume;
use cmdr_local::LocalVolume;
use cmdr_operation_log::types::Initiator;

const WAIT: Duration = Duration::from_secs(5);

/// `x/link -> ../real/inner` holding `kept.txt`, plus `x/y` (where a lexical
/// `..` lands) and `real/y` (where the OS's `..` through the link lands).
struct LinkTree {
    dir: TestDir,
}

/// What's left on disk after a delete, plus whether it reported a failure.
#[derive(Debug, PartialEq, Eq)]
struct Left {
    link: bool,
    target_folder: bool,
    target_child: bool,
    lexical_y: bool,
    physical_y: bool,
    errors: usize,
}

impl LinkTree {
    fn new(name: &str) -> Self {
        let dir = TestDir::new(name);
        std::fs::create_dir_all(dir.join("real/inner")).unwrap();
        std::fs::write(dir.join("real/inner/kept.txt"), b"the only copy").unwrap();
        std::fs::write(dir.join("real/y"), b"real").unwrap();
        std::fs::create_dir_all(dir.join("x")).unwrap();
        std::fs::write(dir.join("x/y"), b"x").unwrap();
        cmdr_fs::testing::symlink("../real/inner", dir.join("x/link")).unwrap();
        Self { dir }
    }

    /// The spelling of `rel` under the tree, byte for byte, at the native row door.
    fn wire(&self, rel: &str) -> AppPathBuf {
        AppPathBuf::from_native_row(&self.text(rel)).expect("a row spelling")
    }

    fn text(&self, rel: &str) -> PathBuf {
        PathBuf::from(format!("{}/{rel}", self.dir.to_string_lossy()))
    }

    fn left(&self, errors: usize) -> Left {
        let there = |rel: &str| std::fs::symlink_metadata(self.dir.join(rel)).is_ok();
        Left {
            link: there("x/link"),
            target_folder: there("real/inner"),
            target_child: there("real/inner/kept.txt"),
            lexical_y: there("x/y"),
            physical_y: there("real/y"),
            errors,
        }
    }

    /// Deletes `rel` the way the IPC command does, on the boot disk's engine
    /// (`volume: None`) or through a local volume registered under an id.
    async fn delete(&self, rel: &str, through_a_volume: bool) -> Left {
        let engine = TestOperations::new();
        let volume_id = through_a_volume.then(|| {
            let id = format!(
                "wire-shape-{}-{}",
                self.dir.file_name().unwrap().to_string_lossy(),
                std::process::id()
            );
            let volume =
                LocalVolume::local_folder("Test", self.dir.to_path_buf(), crate::host::testing::pane_order_host());
            engine
                .volumes()
                .register(&test_volume_id(&id), Arc::new(volume) as Arc<dyn Volume>);
            id
        });
        let events = Arc::new(CollectorEventSink::new());
        let started = engine
            .delete_files_start(
                Arc::clone(&events) as Arc<dyn OperationEventSink>,
                vec![self.wire(rel)],
                WriteOperationConfig::default(),
                volume_id.map(VolumeId::from_wire),
                Initiator::User,
                None,
            )
            .await;
        if started.is_ok() {
            wait_until_async(WAIT, "the delete to settle", || {
                !events.settled.lock_ignore_poison().is_empty()
            })
            .await;
        }
        let errors = events.errors.lock_ignore_poison().len() + usize::from(started.is_err());
        self.left(errors)
    }
}

/// The healthy baseline: the bare link path removes the link and keeps its target.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_delete_of_a_folder_link_removes_the_link_and_keeps_its_target() {
    for through_a_volume in [false, true] {
        let tree = LinkTree::new(&format!("wire_shape_delete_bare_{through_a_volume}"));
        assert_eq!(
            tree.delete("x/link", through_a_volume).await,
            Left {
                link: false,
                target_folder: true,
                target_child: true,
                lexical_y: true,
                physical_y: true,
                errors: 0,
            },
            "through a volume: {through_a_volume}"
        );
    }
}

/// A trailing `/` once made the OS follow the link, so both engines walked and
/// emptied the TARGET (data loss through a raw IPC call; this cell pinned it). The
/// wire now drops it (`crate::wire_paths`, `80dd3735cc`), so the cell reads like the
/// bare one above. `trailing_separator_tests.rs` holds the guard's own cells; the
/// typed path's `from_wire` absorbs the guard.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_delete_of_a_folder_link_with_a_trailing_slash_removes_only_the_link() {
    for through_a_volume in [false, true] {
        let tree = LinkTree::new(&format!("wire_shape_delete_slash_{through_a_volume}"));
        assert_eq!(
            tree.delete("x/link/", through_a_volume).await,
            Left {
                link: false,
                target_folder: true,
                target_child: true,
                lexical_y: true,
                physical_y: true,
                errors: 0,
            },
            "through a volume: {through_a_volume}"
        );
    }
}

/// The OS reads `link/..` as the target's parent, so `x/link/../y` names `real/y`, ❌ not the `x/y`
/// its text suggests. No typed door spells a `..` (the row door refuses it, as `from_wire`
/// does), so neither engine can be handed one, and nothing is deleted: re-pinned by design
/// since a typed start crosses by canonical twin, where a `std::path` start deleted `real/y`.
#[test]
fn a_delete_through_a_dot_dot_across_a_folder_link_has_no_typed_path() {
    let tree = LinkTree::new("wire_shape_delete_dot_dot");
    assert_eq!(
        AppPathBuf::from_native_row(&tree.text("x/link/../y")),
        Err(cmdr_fs::app_path::NotAnAppPath::DotName)
    );
    assert_eq!(
        tree.left(0),
        Left {
            link: true,
            target_folder: true,
            target_child: true,
            lexical_y: true,
            physical_y: true,
            errors: 0,
        }
    );
}
