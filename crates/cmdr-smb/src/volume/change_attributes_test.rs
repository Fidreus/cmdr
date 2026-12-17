//! The attribute word a change sends: the four replaced, every other bit kept.

use cmdr_fs::metadata::DosAttributes;
use smb2::FileAttributes;

use super::word_with_dos;

#[test]
fn the_four_are_replaced_and_every_other_bit_kept() {
    let current = FileAttributes::new(
        FileAttributes::READONLY
            | FileAttributes::HIDDEN
            | FileAttributes::TEMPORARY
            | FileAttributes::OFFLINE
            | FileAttributes::NOT_CONTENT_INDEXED,
    );
    let word = word_with_dos(current, DosAttributes::SYSTEM | DosAttributes::ARCHIVE);
    assert_eq!(
        word.bits(),
        FileAttributes::SYSTEM
            | FileAttributes::ARCHIVE
            | FileAttributes::TEMPORARY
            | FileAttributes::OFFLINE
            | FileAttributes::NOT_CONTENT_INDEXED
    );
}

#[test]
fn clearing_all_four_leaves_only_the_rest() {
    let current = FileAttributes::new(FileAttributes::ARCHIVE | FileAttributes::HIDDEN | FileAttributes::DIRECTORY);
    let word = word_with_dos(current, DosAttributes::NONE);
    assert_eq!(
        word.bits(),
        FileAttributes::DIRECTORY,
        "smb2 masks DIRECTORY out and sends NORMAL for what's left"
    );
}
