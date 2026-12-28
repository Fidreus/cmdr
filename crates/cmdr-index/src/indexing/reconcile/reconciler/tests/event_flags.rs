//! Which of a watcher's flags make an event worth acting on.

use super::*;

/// Each of these is enough on its own. Only FSEvents says what a path is beside what
/// happened to it: `notify`'s backends often leave the type out, and an owner or tag
/// change on macOS arrives as nothing but a type.
#[test]
fn any_one_flag_brings_a_file_into_the_index() {
    let alone = [
        FsEventFlags {
            item_created: true,
            ..Default::default()
        },
        FsEventFlags {
            item_modified: true,
            ..Default::default()
        },
        FsEventFlags {
            item_renamed: true,
            ..Default::default()
        },
        FsEventFlags {
            item_is_file: true,
            ..Default::default()
        },
        FsEventFlags {
            item_is_dir: true,
            ..Default::default()
        },
    ];
    let space = IndexPathSpace::root();
    for flags in alone {
        let (writer, _dir, conn) = setup_test_writer();
        let test_dir = non_excluded_tempdir();
        let folder = space.absolute(&crate::indexing::paths::app_text::native_text(test_dir.path()));
        ensure_path_in_db(&writer.db_path(), &folder, &writer);
        std::fs::write(test_dir.path().join("note.txt"), "x").unwrap();
        let path = format!("{folder}/note.txt");

        process_fs_event(
            &make_event(&path, 1, flags.clone()),
            &space,
            &conn,
            &writer,
            None,
            &mut None,
        );
        writer.flush_blocking().unwrap();

        assert!(store::resolve_path(&conn, &path).unwrap().is_some(), "{flags:?}");
        writer.shutdown();
    }
}
