//! Sorting by Finder tags: the comparator, the volume fallback, the keyed bulk sort, and
//! what re-places a row when its tags change.
//!
//! Where a tag change re-sorts a LISTING's row is `caching_update_test`; the sweep and the
//! holds are `fact_sweep_test`.

use cmdr_fs::entry::{FileEntry, TagRef};
use cmdr_fs::volume::SupportedDates;
use cmdr_sort::{DirectorySortMode, SortColumn, SortOrder};

use super::sorting::{EffectiveSort, TagReads, sort_key_changed};
use super::sorting_test_support::{every_date, make_entry, sort_entries};
use super::testing::collator_for;

fn tagged(name: &str, tags: &[&str]) -> FileEntry {
    let mut entry = make_entry(name, false, Some(1), Some(1));
    entry.tags = tags
        .iter()
        .map(|tag| TagRef {
            name: (*tag).to_string(),
            color: 0,
        })
        .collect();
    entry
}

fn sorted_names(mut entries: Vec<FileEntry>, order: SortOrder) -> Vec<String> {
    sort_entries(&mut entries, SortColumn::Tags, order, DirectorySortMode::LikeFiles);
    entries.iter().map(|e| e.name.wire().into_owned()).collect()
}

fn fixture() -> Vec<FileEntry> {
    vec![
        tagged("none_b.txt", &[]),
        tagged("work.txt", &["Work"]),
        tagged("red_work.txt", &["Red", "Work"]),
        tagged("red.txt", &["Red"]),
        tagged("none_a.txt", &[]),
        tagged("green.txt", &["Green"]),
    ]
}

/// Tag names compare element by element in each file's own order; a shorter prefix ranks
/// first. Untagged rows come last, A to Z.
#[test]
fn ascending_orders_by_tag_names_with_a_shorter_prefix_first_and_untagged_last() {
    assert_eq!(
        sorted_names(fixture(), SortOrder::Ascending),
        [
            "green.txt",
            "red.txt",
            "red_work.txt",
            "work.txt",
            "none_a.txt",
            "none_b.txt"
        ]
    );
}

/// The arrow flips the tagged block only: untagged rows stay last, still A to Z.
#[test]
fn descending_flips_the_tagged_block_and_leaves_untagged_last() {
    assert_eq!(
        sorted_names(fixture(), SortOrder::Descending),
        [
            "work.txt",
            "red_work.txt",
            "red.txt",
            "green.txt",
            "none_a.txt",
            "none_b.txt"
        ]
    );
}

/// Two rows with the same tags fall to the name tie-break.
#[test]
fn equal_tags_fall_to_the_name() {
    let rows = vec![tagged("b.txt", &["Red"]), tagged("a.txt", &["Red"])];
    assert_eq!(sorted_names(rows, SortOrder::Ascending), ["a.txt", "b.txt"]);
}

/// Tag names collate like names do: an accent's spelling doesn't decide, so `Ärlig` sorts
/// with the A's in English and after Z in Swedish.
#[test]
fn tag_names_collate_in_the_reading_language() {
    let rows = || {
        vec![
            tagged("1.txt", &["Zebra"]),
            tagged("2.txt", &["Ärlig"]),
            tagged("3.txt", &["Apa"]),
        ]
    };
    for (locale, expected) in [("en", ["3.txt", "2.txt", "1.txt"]), ("sv", ["3.txt", "1.txt", "2.txt"])] {
        let mut entries = rows();
        super::sorting::sort_entries(
            &collator_for(locale),
            &mut entries,
            every_date(SortColumn::Tags, SortOrder::Ascending, DirectorySortMode::LikeFiles),
        );
        let names: Vec<String> = entries.iter().map(|e| e.name.wire().into_owned()).collect();
        assert_eq!(names, expected, "in {locale}");
    }
}

/// Folders still lead under the default directory mode, each block ordered by tags.
#[test]
fn folders_lead_and_each_block_orders_by_tags() {
    let mut folder = make_entry("folder", true, None, Some(1));
    folder.tags = vec![TagRef {
        name: "Red".to_string(),
        color: 0,
    }];
    let mut rows = vec![tagged("plain.txt", &[]), tagged("blue.txt", &["Blue"]), folder];
    sort_entries(
        &mut rows,
        SortColumn::Tags,
        SortOrder::Ascending,
        DirectorySortMode::LikeFiles,
    );
    let names: Vec<String> = rows.iter().map(|e| e.name.wire().into_owned()).collect();
    assert_eq!(names, ["folder", "blue.txt", "plain.txt"]);
}

/// "Folders always by name" keeps folders A to Z whatever their tags.
#[test]
fn always_by_name_keeps_folders_by_name() {
    let mut zed = make_entry("zed", true, None, Some(1));
    zed.tags = vec![TagRef {
        name: "Red".to_string(),
        color: 0,
    }];
    let alpha = make_entry("alpha", true, None, Some(1));
    let mut rows = vec![zed, alpha];
    sort_entries(
        &mut rows,
        SortColumn::Tags,
        SortOrder::Descending,
        DirectorySortMode::AlwaysByName,
    );
    let names: Vec<String> = rows.iter().map(|e| e.name.wire().into_owned()).collect();
    assert_eq!(names, ["alpha", "zed"]);
}

/// A volume that can't hold tags sorts by name instead, and the order still follows the arrow.
#[test]
fn a_volume_without_tags_falls_back_to_name() {
    let sort = EffectiveSort::resolve(
        SortColumn::Tags,
        SortOrder::Descending,
        DirectorySortMode::LikeFiles,
        SupportedDates::ALL,
        TagReads::Unreadable,
    );
    assert_eq!(sort.column(), SortColumn::Name);
    assert_eq!(sort.order(), SortOrder::Descending);
}

/// Only a change to the tag NAMES can move a row: a recolor can't, and neither can a
/// non-tag field under this sort.
#[test]
fn only_a_change_to_the_tag_names_moves_a_row() {
    let sort = every_date(SortColumn::Tags, SortOrder::Ascending, DirectorySortMode::LikeFiles);
    let before = tagged("a.txt", &["Red"]);

    let mut recolored = before.clone();
    recolored.tags[0].color = 6;
    assert!(!sort_key_changed(&before, &recolored, &sort));

    let mut resized = before.clone();
    resized.size = Some(999);
    assert!(!sort_key_changed(&before, &resized, &sort));

    assert!(sort_key_changed(&before, &tagged("a.txt", &["Blue"]), &sort));
    assert!(sort_key_changed(&before, &tagged("a.txt", &[]), &sort));
    assert!(sort_key_changed(&before, &tagged("a.txt", &["Red", "Work"]), &sort));

    // Under another sort the same change moves nothing.
    let by_name = every_date(SortColumn::Name, SortOrder::Ascending, DirectorySortMode::LikeFiles);
    assert!(!sort_key_changed(&before, &tagged("a.txt", &["Blue"]), &by_name));
}
