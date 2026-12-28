//! What the per-file throttle may hold back: a plain file's rewrite, and nothing else.

use super::*;
use crate::indexing::paths::app_text::native_text;

const WINDOW: Duration = Duration::from_secs(60);

/// A live reconciler whose throttle spares `exempt`, over an indexed folder.
struct Live {
    reconciler: EventReconciler,
    writer: IndexWriter,
    conn: Connection,
    _db_dir: tempfile::TempDir,
    folder: tempfile::TempDir,
}

impl Live {
    fn sparing(exempt: impl FnOnce(&str) -> Option<String>) -> Self {
        let (writer, db_dir, conn) = setup_test_writer();
        let folder = non_excluded_tempdir();
        let path = native_text(folder.path()).to_string();
        ensure_path_in_db(&writer.db_path(), &path, &writer);
        let mut reconciler = EventReconciler::with_space_and_throttle(
            root_volume_id(),
            IndexPathSpace::root(),
            Throttle::with_window(WINDOW, exempt(&path)),
            VolumeWork::for_test(&root_volume_id()),
        );
        reconciler.scan_trigger = ScanTrigger::Disabled;
        // Queued walks stay queued, so only the events write here.
        reconciler.set_rescan_active_for_test(true);
        reconciler.switch_to_live();
        Self {
            reconciler,
            writer,
            conn,
            _db_dir: db_dir,
            folder,
        }
    }

    fn hear_of(&mut self, name: &str, flags: FsEventFlags) {
        let path = native_text(&self.folder.path().join(name)).to_string();
        self.reconciler.process_live_event(
            &make_event(&path, 1, flags),
            &self.conn,
            &self.writer,
            &mut HashSet::new(),
        );
        self.writer.flush_blocking().unwrap();
    }

    fn row(&self, name: &str) -> Option<store::EntryRow> {
        let path = native_text(&self.folder.path().join(name)).to_string();
        let id = store::resolve_path(&self.conn, &path).unwrap()?;
        IndexStore::get_entry_by_id(&self.conn, id).unwrap()
    }
}

/// A folder changing twice in a minute isn't a file being rewritten: held back, it would
/// be applied as a file and take its contents out of the index.
#[test]
fn a_busy_folder_stays_a_folder_when_the_window_ends() {
    let mut live = Live::sparing(|_| None);
    std::fs::create_dir(live.folder.path().join("busy")).unwrap();
    live.hear_of("busy", created_dir_flags());
    live.hear_of("busy", created_dir_flags());

    let past_the_window = Instant::now() + WINDOW + Duration::from_secs(1);
    let applied = live.reconciler.sweep_throttle(&live.writer, past_the_window);
    live.writer.flush_blocking().unwrap();

    assert!(applied.is_empty(), "nothing was held back");
    assert!(live.row("busy").unwrap().is_directory);
}

#[test]
fn a_download_shows_its_size_as_it_grows() {
    let mut live = Live::sparing(|folder| Some(folder.to_string()));
    for size in [1_000, 2_000] {
        std::fs::write(live.folder.path().join("movie.part"), vec![b'x'; size]).unwrap();
        live.hear_of("movie.part", modified_file_flags());
        assert_eq!(live.row("movie.part").unwrap().logical_size, Some(size as u64));
    }
}

/// A path that can't be looked at isn't one that's gone. Here a link that leads to itself
/// stands in the way; a permission or a drive on its way out reads the same.
#[cfg(unix)] // `ELOOP`, a POSIX errno: Windows can call a looping link's path "not found"
#[test]
fn a_path_nobody_could_look_at_keeps_its_row() {
    let mut live = Live::sparing(|_| None);
    let blocked = live.folder.path().join("blocked");
    std::fs::create_dir(&blocked).unwrap();
    std::fs::write(blocked.join("note.txt"), "x").unwrap();
    ensure_path_in_db(&live.writer.db_path(), &native_text(&blocked), &live.writer);
    live.hear_of("blocked/note.txt", created_file_flags());
    assert!(live.row("blocked/note.txt").is_some(), "precondition: it's indexed");

    cmdr_fs::dir_read::remove_dir_all(&blocked).unwrap();
    cmdr_fs::testing::symlink(&blocked, &blocked).unwrap();
    for flags in [removed_file_flags(), modified_file_flags()] {
        live.hear_of("blocked/note.txt", flags);
        live.reconciler.flush_deletes(&live.writer);
        live.writer.flush_blocking().unwrap();
        assert!(live.row("blocked/note.txt").is_some());
    }
}
