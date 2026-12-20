//! Sorting by attributes: flags first by how much they matter, then the mode, and rows with no
//! attribute facts last in both directions.

use cmdr_fs::entry::FileEntry;
use cmdr_fs::metadata::{DosAttributes, ListedFlags, UserFlags};
use cmdr_sort::{DirectorySortMode, SortColumn, SortOrder};

use super::sorting::sort_key_changed;
use super::sorting_test_support::{every_date, make_entry, sort_entries};

fn row(name: &str, permissions: u32, flags: Option<ListedFlags>) -> FileEntry {
    let mut entry = make_entry(name, false, Some(1), Some(1));
    entry.permissions = permissions;
    entry.listed_flags = flags;
    entry
}

fn names(mut rows: Vec<FileEntry>, order: SortOrder) -> Vec<String> {
    sort_entries(&mut rows, SortColumn::Attributes, order, DirectorySortMode::LikeFiles);
    rows.iter().map(|e| e.name.wire().into_owned()).collect()
}

fn user(flags: UserFlags) -> Option<ListedFlags> {
    ListedFlags::from_user(flags)
}

fn local_rows() -> Vec<FileEntry> {
    vec![
        row("plain.txt", 0o644, None),
        row("hidden.txt", 0o644, user(UserFlags::HIDDEN)),
        row("locked.txt", 0o644, user(UserFlags::LOCKED)),
        row("exec.sh", 0o755, None),
        row("locked_hidden.txt", 0o644, user(UserFlags::LOCKED | UserFlags::HIDDEN)),
        row("private.txt", 0o600, None),
    ]
}

/// Descending is the default order: special rows first, then the mode as a number (so the
/// identical `rw-r--r--` rows sit together, and owner bits outrank group and other).
#[test]
fn descending_puts_locked_and_hidden_first_then_groups_identical_modes() {
    assert_eq!(
        names(local_rows(), SortOrder::Descending),
        [
            "locked_hidden.txt",
            "locked.txt",
            "hidden.txt",
            "exec.sh",
            "plain.txt",
            "private.txt"
        ]
    );
}

#[test]
fn ascending_puts_plain_files_first() {
    assert_eq!(
        names(local_rows(), SortOrder::Ascending),
        [
            "private.txt",
            "plain.txt",
            "exec.sh",
            "hidden.txt",
            "locked.txt",
            "locked_hidden.txt"
        ]
    );
}

/// DOS letters weigh Read-only over System over Hidden over Archive, so the Archive bit on
/// nearly every SMB file doesn't float anything.
#[test]
fn dos_attributes_rank_read_only_system_hidden_archive() {
    let dos = |name: &str, attributes: DosAttributes| row(name, 0o644, ListedFlags::from_dos(attributes));
    let rows = vec![
        dos("archive.txt", DosAttributes::ARCHIVE),
        dos("hidden.txt", DosAttributes::HIDDEN),
        dos("system.txt", DosAttributes::SYSTEM),
        dos("read_only.txt", DosAttributes::READ_ONLY),
        dos("none.txt", DosAttributes::NONE),
    ];
    assert_eq!(
        names(rows, SortOrder::Descending),
        ["read_only.txt", "system.txt", "hidden.txt", "archive.txt", "none.txt"]
    );
}

/// Rows with no mode and no flags (MTP, WebDAV) rank last whichever way the arrow points.
#[test]
fn rows_with_no_attribute_facts_are_last_in_both_directions() {
    let rows = || {
        vec![
            row("b_no_facts.txt", 0, None),
            row("locked.txt", 0o644, user(UserFlags::LOCKED)),
            row("a_no_facts.txt", 0, None),
            row("plain.txt", 0o644, None),
        ]
    };
    assert_eq!(
        names(rows(), SortOrder::Descending),
        ["locked.txt", "plain.txt", "a_no_facts.txt", "b_no_facts.txt"]
    );
    assert_eq!(
        names(rows(), SortOrder::Ascending),
        ["plain.txt", "locked.txt", "a_no_facts.txt", "b_no_facts.txt"]
    );
}

/// A DOS row with nothing set is still a fact (the share said so), so it doesn't join the
/// no-facts block.
#[test]
fn an_empty_dos_set_counts_as_a_fact() {
    let rows = vec![
        row("none.txt", 0, None),
        row("dos.txt", 0, ListedFlags::from_dos(DosAttributes::NONE)),
    ];
    assert_eq!(names(rows, SortOrder::Descending), ["dos.txt", "none.txt"]);
}

#[test]
fn only_a_change_to_the_mode_or_the_flags_moves_a_row() {
    let sort = every_date(
        SortColumn::Attributes,
        SortOrder::Descending,
        DirectorySortMode::LikeFiles,
    );
    let before = row("a.txt", 0o644, None);

    assert!(!sort_key_changed(&before, &row("a.txt", 0o644, None), &sort));
    assert!(sort_key_changed(&before, &row("a.txt", 0o600, None), &sort));
    assert!(sort_key_changed(
        &before,
        &row("a.txt", 0o644, user(UserFlags::LOCKED)),
        &sort
    ));
    // The file type bits above the permission bits aren't part of the key.
    assert!(!sort_key_changed(&before, &row("a.txt", 0o100_644, None), &sort));

    let by_name = every_date(SortColumn::Name, SortOrder::Ascending, DirectorySortMode::LikeFiles);
    assert!(!sort_key_changed(&before, &row("a.txt", 0o600, None), &by_name));
}
