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
        let folder = space.absolute(&native_text(test_dir.path()));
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

/// A folder moved in from somewhere Cmdr doesn't watch arrives as one rename, with
/// nothing said about its contents, so it has to be walked.
#[test]
fn a_folder_that_was_moved_in_asks_for_a_walk() {
    let (writer, _dir, conn) = setup_test_writer();
    let space = IndexPathSpace::root();
    let test_dir = non_excluded_tempdir();
    let folder = space.absolute(&native_text(test_dir.path()));
    ensure_path_in_db(&writer.db_path(), &folder, &writer);
    std::fs::create_dir(test_dir.path().join("moved-in")).unwrap();
    let moved = make_event(
        &format!("{folder}/moved-in"),
        1,
        FsEventFlags {
            item_renamed: true,
            item_is_dir: true,
            ..Default::default()
        },
    );

    let mut asked = None;
    process_fs_event(&moved, &space, &conn, &writer, None, &mut asked);
    writer.flush_blocking().unwrap();
    assert_eq!(asked, Some(PathBuf::from(format!("{folder}/moved-in"))));

    asked = None;
    process_fs_event(&moved, &space, &conn, &writer, None, &mut asked);
    assert_eq!(asked, None, "and once it has its row, it doesn't ask again");
    writer.shutdown();
}

#[test]
fn a_change_at_the_top_changes_no_folders_listing() {
    assert_eq!(origin_dir("/top.txt").as_deref(), Some("/"));
    assert_eq!(origin_dir("/"), None);
}
