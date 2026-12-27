//! `FileEntry.listed_flags` on the wire, and what it costs a row.

use crate::entry::FileEntry;
use crate::metadata::{DosAttributes, ListedFlags, UserFlags};

fn row() -> FileEntry {
    FileEntry::from_listed_text("a.txt", "/x/a.txt", false, false).expect("a plain row")
}

#[test]
fn a_row_with_no_flags_sends_no_bytes_for_them() {
    let json = serde_json::to_value(row()).expect("serializes");
    assert!(json.as_object().expect("an object").get("listedFlags").is_none());
}

#[test]
fn flags_cross_the_wire_tagged_by_scheme_and_read_back() {
    let local = FileEntry {
        listed_flags: Some(ListedFlags::User(UserFlags::LOCKED)),
        ..row()
    };
    let json = serde_json::to_value(&local).expect("serializes");
    assert_eq!(json["listedFlags"], serde_json::json!({ "user": 2 }));
    let back: FileEntry = serde_json::from_value(json).expect("reads back");
    assert_eq!(back.listed_flags, local.listed_flags);

    let share = FileEntry {
        listed_flags: Some(ListedFlags::Dos(DosAttributes::NONE)),
        ..row()
    };
    let json = serde_json::to_value(&share).expect("serializes");
    assert_eq!(json["listedFlags"], serde_json::json!({ "dos": 0 }));
}

#[test]
fn a_payload_without_the_field_reads_as_none() {
    let mut json = serde_json::to_value(row()).expect("serializes");
    json.as_object_mut().expect("an object").remove("listedFlags");
    let back: FileEntry = serde_json::from_value(json).expect("reads back");
    assert_eq!(back.listed_flags, None);
}

/// The row cache holds one `FileEntry` per listed row: the field must fit in existing padding
/// or cost at most 8 bytes (`crates/cmdr-fs/DETAILS.md`, `ListedFlags`).
#[test]
fn the_field_costs_the_cache_no_more_than_eight_bytes_a_row() {
    assert_eq!(size_of::<Option<ListedFlags>>(), 2);
    assert_eq!(
        size_of::<FileEntry>(),
        PINNED_SIZE,
        "FileEntry's size changed: update the pin on purpose"
    );
}

/// 16 of them are `version`'s: its 8, and what the row's 16-byte alignment rounds up to.
const PINNED_SIZE: usize = 720;
