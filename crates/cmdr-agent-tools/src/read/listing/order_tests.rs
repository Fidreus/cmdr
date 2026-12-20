//! `list_dir`'s name order against the panes' (#2107): the same collator, folders first, and the
//! tie-break, held to `cmdr-listing`'s own sort.

use cmdr_sort::{DirectorySortMode, SortOrder};

use super::*;
use crate::test_support::{DAYS, names};

/// A named row with an exact, settled size, for the ordering tests.
fn row(name: &str, kind: RowKind, size: Option<u64>) -> ChildEntry {
    ChildEntry::new(name.to_string(), kind, SizeClaim::exact(size), size, &DAYS)
}

/// Mixed case, accents, numbers, a dotfile, a space, a hyphen, and folders among files: the
/// shapes where a byte order and a pane's collation part ways.
const MIXED_NAMES: [(&str, bool); 17] = [
    ("file10.txt", false),
    ("File2.txt", false),
    ("file1.txt", false),
    ("beta", true),
    ("Alpha", true),
    ("äpple.txt", false),
    ("Zeta.txt", false),
    ("zeta", false),
    ("Ärlig", true),
    (".hidden", false),
    ("a b", true),
    ("a-b", false),
    ("résumé.pdf", false),
    ("resume.pdf", false),
    ("img_9.jpg", false),
    ("img_10.jpg", false),
    ("Ωmega", true),
];

fn mixed_rows() -> Vec<ChildEntry> {
    MIXED_NAMES
        .iter()
        .map(|(name, is_dir)| {
            let kind = if *is_dir { RowKind::Folder } else { RowKind::File };
            row(name, kind, Some(1))
        })
        .collect()
}

/// What the pane would show for `MIXED_NAMES`: its own comparator over the same names, in the
/// asked direction, folders first (the pane's default).
fn pane_order(order: SortOrder, mode: DirectorySortMode) -> Vec<String> {
    use cmdr_fs::entry::FileEntry;
    use cmdr_fs::volume::SupportedDates;
    use cmdr_listing::{EffectiveSort, TagReads, sort_entries};
    use cmdr_sort::SortColumn;

    let mut entries: Vec<FileEntry> = MIXED_NAMES
        .iter()
        .map(|(name, is_dir)| FileEntry::test_row(name, format!("/x/{name}"), *is_dir, false))
        .collect();
    let sort = EffectiveSort::resolve(
        SortColumn::Name,
        order,
        mode,
        SupportedDates::default(),
        TagReads::Unreadable,
    );
    sort_entries(&names(), &mut entries, sort);
    entries.iter().map(|e| e.listed_name().into_owned()).collect()
}

fn listed(order: Order, folders_first: bool) -> Vec<String> {
    let opts = ListOptions {
        sort_by: SortBy::Name,
        order,
        limit: MAX_LIMIT,
        ..ListOptions::default()
    };
    sort_and_page(mixed_rows(), &opts, &names(), folders_first)
        .rows
        .into_iter()
        .map(|row| row.name)
        .collect()
}

#[test]
fn list_dir_orders_names_the_way_the_panes_do_in_both_directions() {
    for mode in [DirectorySortMode::LikeFiles, DirectorySortMode::AlwaysByName] {
        assert_eq!(listed(Order::Asc, true), pane_order(SortOrder::Ascending, mode));
        assert_eq!(listed(Order::Desc, true), pane_order(SortOrder::Descending, mode));
    }
}

/// A person who turned "folders first" off sees names ranked across folders and files, and so
/// does the agent (the host reports the setting).
#[test]
fn with_folders_first_off_names_rank_across_folders_and_files_like_the_pane() {
    let mixed = DirectorySortMode::MixedWithFiles;
    assert_eq!(listed(Order::Asc, false), pane_order(SortOrder::Ascending, mixed));
    assert_eq!(listed(Order::Desc, false), pane_order(SortOrder::Descending, mixed));
    assert_ne!(
        listed(Order::Asc, false),
        listed(Order::Asc, true),
        "the setting changes the order"
    );
}

/// The same fact, spelled out: byte order put `Alpha` and `Ärlig` after every lowercase name and
/// `img_10` before `img_9`, and mixed folders in with the files.
#[test]
fn the_order_holds_folders_first_numbers_by_value_and_accents_beside_their_letters() {
    let asc = listed(Order::Asc, true);
    let at = |name: &str| {
        asc.iter()
            .position(|n| n == name)
            .unwrap_or_else(|| panic!("{name} in {asc:?}"))
    };
    let last_folder = MIXED_NAMES
        .iter()
        .filter(|(_, d)| *d)
        .map(|(n, _)| at(n))
        .max()
        .expect("folders");
    let first_file = MIXED_NAMES
        .iter()
        .filter(|(_, d)| !*d)
        .map(|(n, _)| at(n))
        .min()
        .expect("files");
    assert!(last_folder < first_file, "folders first: {asc:?}");
    assert!(at("img_9.jpg") < at("img_10.jpg"), "numbers by value: {asc:?}");
    assert!(
        at("file1.txt") < at("File2.txt") && at("File2.txt") < at("file10.txt"),
        "{asc:?}"
    );
    assert!(
        at("Alpha") < at("beta"),
        "case doesn't push a capital to the front or back: {asc:?}"
    );
    assert!(
        at("resume.pdf") < at("résumé.pdf") && at("résumé.pdf") < at("zeta"),
        "{asc:?}"
    );
    // Descending keeps the folders in front and flips each group.
    let desc = listed(Order::Desc, true);
    assert_eq!(desc[0], "Ωmega", "{desc:?}");
    assert_eq!(desc[desc.len() - 1], ".hidden", "{desc:?}");
}

/// A tie on size or date breaks on the collated name (numbers by value: `B2` before `b10`), so a
/// page is stable and a pane's stable sort over a name-ordered folder reads the same way.
#[test]
fn ties_on_size_and_date_break_on_the_collated_name() {
    let tied = || -> Vec<ChildEntry> {
        ["b10.txt", "B2.txt", "a1.txt", "é.txt"]
            .iter()
            .map(|name| {
                ChildEntry::new(
                    (*name).to_string(),
                    RowKind::File,
                    SizeClaim::exact(Some(5)),
                    Some(7),
                    &DAYS,
                )
            })
            .collect()
    };
    for sort_by in [SortBy::Size, SortBy::Modified] {
        for order in [Order::Asc, Order::Desc] {
            let opts = ListOptions {
                sort_by,
                order,
                ..ListOptions::default()
            };
            let rows: Vec<String> = sort_and_page(tied(), &opts, &names(), true)
                .rows
                .into_iter()
                .map(|r| r.name)
                .collect();
            assert_eq!(
                rows,
                ["a1.txt", "B2.txt", "b10.txt", "é.txt"].map(str::to_string),
                "{sort_by:?} {order:?}"
            );
        }
    }
}
