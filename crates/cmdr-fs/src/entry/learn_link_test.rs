//! A link that turns out to point at a folder is rebuilt as a listing would have built it.

use super::FileEntry;

#[test]
fn a_link_that_turns_out_to_be_a_folder_is_built_as_one() {
    let mut learned = FileEntry::test_row("backups.zip", "/d/backups.zip", false, true);
    assert!(
        learned.is_archive,
        "until its kind is known, an archive name reads as an archive"
    );
    learned.learn_link_is_folder();
    let built = FileEntry::test_row("backups.zip", "/d/backups.zip", true, true);
    assert_eq!(format!("{learned:#?}"), format!("{built:#?}"));
    assert!(learned.is_directory && !learned.is_archive);
    assert_eq!(learned.icon_id, "symlink-dir");
}
