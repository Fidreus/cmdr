//! A selection survives a re-sort and the hidden-files toggle exactly, and ⌘A plus one
//! deselection travels both ways as a range and its exceptions, never every row (#1972).

use super::PaneSelection;
use super::testing::{TestEngine, TestListing, TestListingGuard};
use cmdr_fs::entry::FileEntry;
use cmdr_sort::{DirectorySortMode, SortColumn, SortOrder};

const DIR: &str = "/test/selection-remap";
/// Big enough that "every row" would be obvious in the payload.
const FILES: usize = 2_000;

/// `FILES` files `f0000`…, file `i` sized `FILES - i` (so size order reverses name order),
/// plus hidden files `.h0`, `.h1`, `.h2`, in name order.
fn rows() -> Vec<FileEntry> {
    let mut rows: Vec<FileEntry> = (0..3)
        .map(|i| {
            let name = format!(".h{i}");
            FileEntry {
                size: Some(1),
                is_hidden: true,
                ..FileEntry::test_row(&name, format!("{DIR}/{name}"), false, false)
            }
        })
        .collect();
    rows.extend((0..FILES).map(|i| {
        let name = format!("f{i:04}");
        FileEntry {
            size: Some((FILES - i) as u64 * 10),
            ..FileEntry::test_row(&name, format!("{DIR}/{name}"), false, false)
        }
    }));
    rows
}

fn pane(tag: &str) -> TestListingGuard {
    TestListing::new()
        .path(DIR)
        .include_hidden(false)
        .entries(rows())
        .insert(&TestEngine::new(), tag)
}

/// The names `selection` picks out of the pane's rows at `include_hidden`, sorted.
fn names(listing: &TestListingGuard, include_hidden: bool, selection: &PaneSelection) -> Vec<String> {
    let mut names: Vec<String> = listing.with_listing(|cached| {
        let rows = cached.rows(include_hidden);
        selection
            .to_indices()
            .into_iter()
            .map(|row| rows.get(row).expect("row exists").listed_name().into_owned())
            .collect()
    });
    names.sort();
    names
}

/// The `FILES` file names minus `skip`, sorted.
fn every_file_but(skip: &[&str]) -> Vec<String> {
    (0..FILES)
        .map(|i| format!("f{i:04}"))
        .filter(|name| !skip.contains(&name.as_str()))
        .collect()
}

fn resort(listing: &TestListingGuard, by: SortColumn, order: SortOrder, selection: &PaneSelection) -> PaneSelection {
    listing
        .engine()
        .inner
        .resort_listing(
            listing.id(),
            by,
            order,
            DirectorySortMode::LikeFiles,
            None,
            false,
            Some(selection),
            None,
        )
        .expect("cached")
        .new_selection
        .expect("a selection was passed")
}

fn toggle(listing: &TestListingGuard, include_hidden: bool, selection: &PaneSelection) -> PaneSelection {
    listing
        .engine()
        .inner
        .set_listing_include_hidden(listing.id(), include_hidden, None, None, Some(selection))
        .expect("cached")
        .new_selection
        .expect("a selection was passed")
}

/// ⌘A, then row 5 (`f0005`) deselected: what the frontend sends.
fn all_but_row_5() -> PaneSelection {
    PaneSelection::Range {
        start: 0,
        end: FILES,
        except: vec![5],
    }
}

#[test]
fn a_resort_carries_all_but_one_as_a_range_with_one_exception() {
    let listing = pane("remap-resort-range");
    let landed = resort(&listing, SortColumn::Size, SortOrder::Ascending, &all_but_row_5());
    // Size ascending reverses name order: `f0005` is now row FILES - 1 - 5.
    assert_eq!(
        landed,
        PaneSelection::Range {
            start: 0,
            end: FILES,
            except: vec![FILES - 6]
        }
    );
    assert_eq!(names(&listing, false, &landed), every_file_but(&["f0005"]));

    // And back, exactly where it started.
    let back = resort(&listing, SortColumn::Name, SortOrder::Ascending, &landed);
    assert_eq!(back, all_but_row_5());
}

#[test]
fn a_resort_carries_a_few_rows_as_rows() {
    let listing = pane("remap-resort-rows");
    let landed = resort(
        &listing,
        SortColumn::Size,
        SortOrder::Ascending,
        &PaneSelection::rows([0, 7]),
    );
    assert_eq!(landed, PaneSelection::rows([FILES - 8, FILES - 1]));
    assert_eq!(names(&listing, false, &landed), vec!["f0000", "f0007"]);
}

#[test]
fn showing_hidden_files_leaves_them_unselected_and_hiding_them_restores_the_range() {
    let listing = pane("remap-hidden-range");
    let shown = toggle(&listing, true, &all_but_row_5());
    // The three hidden files come first and weren't selected; `f0005` moved down by three.
    assert_eq!(
        shown,
        PaneSelection::Range {
            start: 0,
            end: FILES + 3,
            except: vec![0, 1, 2, 8]
        }
    );
    assert_eq!(names(&listing, true, &shown), every_file_but(&["f0005"]));

    let hidden = toggle(&listing, false, &shown);
    assert_eq!(hidden, all_but_row_5());
}

#[test]
fn hiding_a_selected_hidden_file_drops_it_and_keeps_the_rest() {
    let listing = pane("remap-hidden-drop");
    toggle(&listing, true, &PaneSelection::default());
    // Everything selected, `.h0` included, but `f0000` (row 3).
    let selection = PaneSelection::Range {
        start: 0,
        end: FILES + 3,
        except: vec![3],
    };
    let hidden = toggle(&listing, false, &selection);
    assert_eq!(
        hidden,
        PaneSelection::Range {
            start: 0,
            end: FILES,
            except: vec![0]
        }
    );
    assert_eq!(names(&listing, false, &hidden), every_file_but(&["f0000"]));
}

#[test]
fn rows_cross_the_hidden_toggle_by_entry() {
    let listing = pane("remap-hidden-rows");
    let shown = toggle(&listing, true, &PaneSelection::rows([0, 10]));
    assert_eq!(shown, PaneSelection::rows([3, 13]));
    assert_eq!(names(&listing, true, &shown), vec!["f0000", "f0010"]);
}
