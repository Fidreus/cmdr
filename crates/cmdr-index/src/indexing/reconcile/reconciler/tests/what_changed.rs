//! What the per-directory diff takes for a change: a name that became something else (a
//! file where a folder was, a link where either was), and a size or a time on its own.

use super::*;
use crate::indexing::metadata::MetadataSnapshot;

/// One live child with the modified time every row here shares. Only a plain file has a size.
fn live(name: &str, is_directory: bool, is_symlink: bool) -> LiveChild {
    let size = (!is_directory && !is_symlink).then_some(5);
    LiveChild {
        name: name.to_string(),
        is_directory,
        is_symlink,
        snap: MetadataSnapshot {
            logical_size: size,
            physical_size: size,
            modified_at: Some(1_700_000_000),
            inode: None,
            nlink: Some(1),
        },
        tags: None,
    }
}

/// Diff the root's rows against `children` and wait for the writes.
fn diff_the_root(conn: &Connection, writer: &IndexWriter, children: &[LiveChild]) -> (u64, Vec<String>) {
    let rows = IndexStore::list_children_on(ROOT_ID, conn).unwrap();
    let diff = diff_dir_against_db(ROOT_ID, children, &rows, MissingRows::Delete, writer);
    let result = (
        diff.added + diff.updated + diff.removed,
        diff.new_child_dir_names.clone(),
    );
    writer.flush_blocking().unwrap();
    result
}

fn kind_of(conn: &Connection, name: &str) -> (bool, bool) {
    let id = IndexStore::resolve_component(conn, ROOT_ID, name)
        .unwrap()
        .expect("a row");
    let row = IndexStore::get_entry_by_id(conn, id).unwrap().unwrap();
    (row.is_directory, row.is_symlink)
}

/// The modified time can't be the only sign: it has one-second resolution, so a file
/// swapped for a folder right after it was made keeps it, and some devices report
/// none at all. Left alone, the row stayed a file and the folder's whole contents
/// hung below it, in no folder's size.
#[test]
fn a_name_that_changed_type_is_rewritten_even_when_its_modified_time_did_not() {
    const FILE: (bool, bool) = (false, false);
    const FOLDER: (bool, bool) = (true, false);
    const LINK: (bool, bool) = (false, true);
    for (was, is) in [
        (FILE, FOLDER),
        (FOLDER, FILE),
        (FILE, LINK),
        (LINK, FILE),
        (FOLDER, LINK),
        (LINK, FOLDER),
    ] {
        let (writer, _dir, conn) = setup_test_writer();
        diff_the_root(&conn, &writer, &[live("thing", was.0, was.1)]);
        assert_eq!(kind_of(&conn, "thing"), was);

        let (changes, new_dirs) = diff_the_root(&conn, &writer, &[live("thing", is.0, is.1)]);

        assert_eq!(kind_of(&conn, "thing"), is, "(folder, link): {was:?} → {is:?}");
        assert_eq!(changes, 1, "one row changed");
        let walk: &[&str] = if is == FOLDER { &["thing"] } else { &[] };
        assert_eq!(new_dirs, walk, "only a new folder has contents to walk");
        writer.shutdown();
    }
}

/// A size alone, or a modified time alone, is a change. A save inside the same second
/// keeps the time, and one that swaps a letter keeps the size.
#[test]
fn either_a_new_size_or_a_new_time_rewrites_a_file() {
    let file = |size: u64, modified_at: u64| LiveChild {
        snap: MetadataSnapshot {
            logical_size: Some(size),
            physical_size: Some(size),
            modified_at: Some(modified_at),
            inode: None,
            nlink: Some(1),
        },
        ..live("note.txt", false, false)
    };
    for (size, modified_at) in [(6, 100), (5, 101)] {
        let (writer, _dir, conn) = setup_test_writer();
        diff_the_root(&conn, &writer, &[file(5, 100)]);

        diff_the_root(&conn, &writer, &[file(size, modified_at)]);

        let row = &IndexStore::list_children_on(ROOT_ID, &conn).unwrap()[0];
        assert_eq!((row.logical_size, row.modified_at), (Some(size), Some(modified_at)));
        writer.shutdown();
    }
}

/// A folder whose own modified time moved (something in it did) stays the row it was,
/// contents and all. Deleting and re-adding it would empty it until the walk got there.
#[test]
fn a_changed_folder_keeps_its_row_and_what_is_below_it() {
    let (writer, _dir, conn) = setup_test_writer();
    diff_the_root(&conn, &writer, &[live("folder", true, false)]);
    let folder = IndexStore::resolve_component(&conn, ROOT_ID, "folder")
        .unwrap()
        .unwrap();
    diff_dir_against_db(
        folder,
        &[live("inside.txt", false, false)],
        &[],
        MissingRows::Delete,
        &writer,
    );
    writer.flush_blocking().unwrap();

    let (untouched, _) = diff_the_root(&conn, &writer, &[live("folder", true, false)]);
    assert_eq!(untouched, 0, "one that didn't change isn't written at all");
    let mut touched = live("folder", true, false);
    touched.snap.modified_at = Some(1_700_000_001);
    let (changes, _) = diff_the_root(&conn, &writer, &[touched]);
    assert_eq!(changes, 1, "its new time is");

    assert_eq!(
        IndexStore::resolve_component(&conn, ROOT_ID, "folder").unwrap(),
        Some(folder)
    );
    assert!(
        IndexStore::resolve_component(&conn, folder, "inside.txt")
            .unwrap()
            .is_some()
    );
    writer.shutdown();
}
