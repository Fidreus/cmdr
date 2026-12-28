//! What becomes of a rewrite the per-file throttle held back once its file is deleted,
//! renamed, replaced, or loses its folder before the held-back size is applied. The
//! index has to end up saying what the disk says, whichever it was.

use std::collections::HashMap;
use std::time::{Duration, Instant};

use super::rename::{insert_path_chain, rename_test_setup, rename_test_tempdir, run_live_batch};
use super::*;
use crate::indexing::paths::app_text::native_text;
use crate::indexing::reconcile::reconciler::EventReconciler;
use crate::indexing::stress_test_helpers::check_db_consistency;
use crate::indexing::writer::{AggSource, IndexWriter, WriteMessage};

const WINDOW: Duration = Duration::from_secs(60);

/// A live-watched folder whose files are rewritten within one throttle window.
struct Live {
    folder: tempfile::TempDir,
    reconciler: EventReconciler,
    writer: IndexWriter,
    db_path: std::path::PathBuf,
    _db_dir: tempfile::TempDir,
}

impl Live {
    fn new() -> Self {
        let folder = rename_test_tempdir();
        let (writer, db_path, db_dir) = rename_test_setup();
        insert_path_chain(&db_path, folder.path(), &writer);
        writer
            .send(WriteMessage::ComputeAllAggregates { source: AggSource::Sql })
            .unwrap();
        writer.flush_blocking().unwrap();
        let mut reconciler = EventReconciler::new_with_throttle_window(WINDOW);
        // Queued walks stay queued, so only the events write here.
        reconciler.set_rescan_active_for_test(true);
        reconciler.switch_to_live();
        Self {
            folder,
            reconciler,
            writer,
            db_path,
            _db_dir: db_dir,
        }
    }

    fn path(&self, name: &str) -> std::path::PathBuf {
        self.folder.path().join(name)
    }

    /// Give `name` this many bytes and let the loop hear about it.
    fn write(&mut self, name: &str, bytes: usize) {
        std::fs::write(self.path(name), vec![b'x'; bytes]).unwrap();
        let flags = watcher::FsEventFlags {
            item_modified: true,
            item_is_file: true,
            ..Default::default()
        };
        self.batch(&[(name, flags)]);
    }

    fn batch(&mut self, events: &[(&str, watcher::FsEventFlags)]) {
        let mut pending: HashMap<String, watcher::FsChangeEvent> = events
            .iter()
            .map(|(name, flags)| {
                let path = native_text(&self.path(name)).to_string();
                (path.clone(), make_event(&path, 1, flags.clone()))
            })
            .collect();
        run_live_batch(&mut pending, &mut self.reconciler, &self.writer, &self.db_path);
    }

    /// The throttle window ends: whatever it held back is applied.
    fn the_window_ends(&mut self) {
        self.reconciler
            .sweep_throttle(&self.writer, Instant::now() + WINDOW + Duration::from_secs(1));
        self.writer.flush_blocking().unwrap();
    }

    /// The indexed size of `name`, or `None` when the index has no such file.
    fn indexed_size(&self, name: &str) -> Option<u64> {
        let conn = IndexStore::open_read_connection(&self.db_path).unwrap();
        let id = store::resolve_path(&conn, &native_text(&self.path(name))).unwrap()?;
        IndexStore::get_entry_by_id(&conn, id).unwrap()?.logical_size
    }

    fn check(&self) {
        check_db_consistency(&IndexStore::open_read_connection(&self.db_path).unwrap());
    }
}

fn removed(is_dir: bool) -> watcher::FsEventFlags {
    watcher::FsEventFlags {
        item_removed: true,
        item_is_file: !is_dir,
        item_is_dir: is_dir,
        ..Default::default()
    }
}

#[cfg(unix)] // only the inode-keyed cells below use it
fn renamed() -> watcher::FsEventFlags {
    watcher::FsEventFlags {
        item_renamed: true,
        item_is_file: true,
        ..Default::default()
    }
}

#[test]
fn a_deleted_file_does_not_come_back_when_the_window_ends() {
    let mut live = Live::new();
    live.write("temp.bin", 1_000);
    live.write("temp.bin", 2_000);
    assert_eq!(
        live.indexed_size("temp.bin"),
        Some(1_000),
        "the second write is held back"
    );

    std::fs::remove_file(live.path("temp.bin")).unwrap();
    live.batch(&[("temp.bin", removed(false))]);
    live.the_window_ends();

    assert_eq!(live.indexed_size("temp.bin"), None);
    live.check();
}

#[test]
fn a_file_in_a_deleted_folder_does_not_come_back_when_the_window_ends() {
    let mut live = Live::new();
    std::fs::create_dir(live.path("build")).unwrap();
    insert_path_chain(&live.db_path, &live.path("build"), &live.writer);
    live.write("build/out.o", 1_000);
    live.write("build/out.o", 2_000);

    cmdr_fs::dir_read::remove_dir_all(live.path("build")).unwrap();
    live.batch(&[("build", removed(true))]);
    live.the_window_ends();

    live.check();
}

/// A new file under the name of one deleted moments ago is a new file, not a rewrite
/// to hold back.
#[test]
fn a_file_made_again_under_a_deleted_ones_name_is_indexed_at_once() {
    let mut live = Live::new();
    live.write("note.txt", 1_000);
    std::fs::remove_file(live.path("note.txt")).unwrap();
    live.batch(&[("note.txt", removed(false))]);

    live.write("note.txt", 1_010);

    assert_eq!(live.indexed_size("note.txt"), Some(1_010));
}

/// How most apps save: write a temporary file, then rename it over the real one. The
/// file ends up with the size it has, neither the one the temporary file was first seen
/// with nor the one an earlier plain write left waiting.
#[cfg(unix)] // inode-keyed: Windows reports a rename as a delete and a create
#[test]
fn a_file_saved_by_renaming_over_it_has_the_size_it_was_saved_with() {
    let mut live = Live::new();
    live.write("report.txt", 500);
    live.write("report.txt", 700);
    live.write("report.tmp", 1_000);
    live.write("report.tmp", 3_000);

    std::fs::rename(live.path("report.tmp"), live.path("report.txt")).unwrap();
    live.batch(&[("report.tmp", renamed()), ("report.txt", renamed())]);

    assert_eq!(live.indexed_size("report.txt"), Some(3_000));
    live.the_window_ends();
    assert_eq!(live.indexed_size("report.txt"), Some(3_000), "and keeps it");
    assert_eq!(live.indexed_size("report.tmp"), None);
    live.check();
}

/// Nothing names a file by its folder's old path again, so a size held back under it is
/// applied with the rename. Later it would overwrite what was written since.
#[cfg(unix)] // inode-keyed: Windows reports a rename as a delete and a create
#[test]
fn a_size_held_back_in_a_renamed_folder_never_replaces_a_newer_one() {
    let mut live = Live::new();
    std::fs::create_dir(live.path("draft")).unwrap();
    let created = watcher::FsEventFlags {
        item_created: true,
        item_is_dir: true,
        ..Default::default()
    };
    live.batch(&[("draft", created)]);
    live.write("draft/data.bin", 1_000);
    live.write("draft/data.bin", 2_000);

    std::fs::rename(live.path("draft"), live.path("final")).unwrap();
    let renamed_folder = watcher::FsEventFlags {
        item_renamed: true,
        item_is_dir: true,
        ..Default::default()
    };
    live.batch(&[("draft", renamed_folder.clone()), ("final", renamed_folder)]);
    assert_eq!(live.indexed_size("final/data.bin"), Some(2_000));

    live.write("final/data.bin", 3_000);
    live.the_window_ends();

    assert_eq!(live.indexed_size("final/data.bin"), Some(3_000));
}
