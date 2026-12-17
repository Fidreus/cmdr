use super::{HIDDEN, NORMAL, READONLY, attributes_adding, flags_of_attributes, settable_flags};
use crate::metadata::UserFlags;

const ARCHIVE: u32 = 0x20;
const DIRECTORY: u32 = 0x10;
const REPARSE_POINT: u32 = 0x400;

#[test]
fn a_read_only_file_is_locked_and_a_read_only_folder_is_not() {
    assert_eq!(flags_of_attributes(READONLY | ARCHIVE, true), UserFlags::LOCKED);
    assert_eq!(
        flags_of_attributes(READONLY | DIRECTORY, false),
        UserFlags::NONE,
        "a folder's read-only bit is Explorer's customization marker"
    );
    assert_eq!(flags_of_attributes(ARCHIVE, true), UserFlags::NONE);
}

#[test]
fn hidden_is_hidden_on_a_file_and_a_folder() {
    assert_eq!(flags_of_attributes(HIDDEN, true), UserFlags::HIDDEN);
    assert_eq!(flags_of_attributes(HIDDEN | DIRECTORY, false), UserFlags::HIDDEN);
    assert_eq!(
        flags_of_attributes(HIDDEN | READONLY, true),
        UserFlags::HIDDEN | UserFlags::LOCKED
    );
}

#[test]
fn only_hidden_and_a_files_locked_can_be_put_on() {
    let every = UserFlags::HIDDEN | UserFlags::LOCKED | UserFlags::APPEND_ONLY | UserFlags::NO_DUMP;
    assert_eq!(settable_flags(every, true), UserFlags::HIDDEN | UserFlags::LOCKED);
    assert_eq!(settable_flags(every, false), UserFlags::HIDDEN);
    assert_eq!(settable_flags(UserFlags::NO_DUMP, true), UserFlags::NONE);
}

#[test]
fn adding_keeps_what_the_item_wears_and_drops_what_the_call_cant_set() {
    assert_eq!(attributes_adding(ARCHIVE, UserFlags::LOCKED, true), ARCHIVE | READONLY);
    assert_eq!(
        attributes_adding(DIRECTORY | REPARSE_POINT, UserFlags::HIDDEN | UserFlags::LOCKED, false),
        HIDDEN,
        "a folder takes Hidden, never Locked, and the filesystem's own bits stay out of the write"
    );
    assert_eq!(attributes_adding(HIDDEN, UserFlags::HIDDEN, true), HIDDEN);
}

#[test]
fn an_empty_word_is_normal() {
    assert_eq!(attributes_adding(DIRECTORY, UserFlags::LOCKED, false), NORMAL);
    assert_eq!(attributes_adding(0, UserFlags::NONE, true), NORMAL);
}

const TEMPORARY: u32 = 0x100;
const OFFLINE: u32 = 0x1000;
const NOT_CONTENT_INDEXED: u32 = 0x2000;
const PINNED: u32 = 0x8_0000;
const UNPINNED: u32 = 0x10_0000;
const SYSTEM: u32 = 0x4;

#[test]
fn a_dos_change_replaces_the_four_and_keeps_every_other_settable_bit() {
    use super::attributes_with_dos;
    use crate::metadata::DosAttributes;
    let wears = READONLY | SYSTEM | TEMPORARY | OFFLINE | NOT_CONTENT_INDEXED | DIRECTORY | REPARSE_POINT;
    assert_eq!(
        attributes_with_dos(wears, DosAttributes::HIDDEN | DosAttributes::ARCHIVE),
        HIDDEN | ARCHIVE | TEMPORARY | OFFLINE | NOT_CONTENT_INDEXED,
        "the filesystem's own bits stay out of the write, the settable rest survives"
    );
}

#[test]
fn a_dos_change_sends_the_pin_the_item_already_wears() {
    use super::attributes_with_dos;
    use crate::metadata::DosAttributes;
    assert_eq!(
        attributes_with_dos(ARCHIVE | PINNED, DosAttributes::HIDDEN),
        HIDDEN | PINNED,
        "a word without the pin could unpin a OneDrive file"
    );
    assert_eq!(attributes_with_dos(ARCHIVE | UNPINNED, DosAttributes::NONE), UNPINNED);
}

#[test]
fn a_dos_change_to_nothing_sends_normal() {
    use super::attributes_with_dos;
    use crate::metadata::DosAttributes;
    assert_eq!(attributes_with_dos(ARCHIVE | DIRECTORY, DosAttributes::NONE), NORMAL);
}
