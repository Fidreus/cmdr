//! Carries a pane's selection across a change that moves its rows (a re-sort, the
//! hidden-files toggle), in the `PaneSelection` shape both ways.
//!
//! The work follows the SHORTER list the frontend sent: for "every row except these" it
//! tracks the rows left out, not the 200k selected, and answers with a range and the rows
//! those landed on. Only a reader that must ask each row (one scan, no copy of the
//! selected names) grows with the listing.

use std::collections::{HashMap, HashSet};

use crate::pane_selection::PaneSelection;
use crate::visible_rows::VisibleRows;

/// The names a selection stands on, taken before a re-sort moves the entries: the
/// selected ones, or for a range the ones it leaves out (the shorter list either way).
pub(crate) enum CarriedNames {
    Selected(HashSet<String>),
    Unselected(HashSet<String>),
}

/// Rows of `[0, len)` that a range leaves out: before it, its exceptions, and after it.
fn rows_left_out(start: usize, end: usize, except: &[usize], len: usize) -> impl Iterator<Item = usize> + '_ {
    (0..start.min(len))
        .chain(except.iter().copied().filter(move |&row| row < len))
        .chain(end.min(len).max(start.min(len))..len)
}

/// Takes the names `selection` stands on in `rows`, before they move.
pub(crate) fn carry_names(rows: &VisibleRows<'_>, selection: &PaneSelection) -> CarriedNames {
    let name_at = |row: usize| rows.get(row).map(|entry| entry.listed_name().into_owned());
    match selection {
        PaneSelection::Rows { indices } => {
            CarriedNames::Selected(indices.iter().filter_map(|&row| name_at(row)).collect())
        }
        PaneSelection::Range { start, end, except } => CarriedNames::Unselected(
            rows_left_out(*start, *end, except, rows.len())
                .filter_map(name_at)
                .collect(),
        ),
    }
}

/// Where carried names landed in `rows`, which must hold the same entries (a re-sort only
/// reorders them), in the shorter shape.
pub(crate) fn land_names(rows: &VisibleRows<'_>, carried: &CarriedNames) -> PaneSelection {
    let (names, selected) = match carried {
        CarriedNames::Selected(names) => (names, true),
        CarriedNames::Unselected(names) => (names, false),
    };
    // One row per name, the last holding it: names are a directory's keys, except for the
    // lossy twins of #1236 (`non_utf8_names_test.rs` pins which twin wins).
    let mut landed: HashMap<&str, usize> = HashMap::with_capacity(names.len());
    if !names.is_empty() {
        for (row, entry) in rows.iter().enumerate() {
            if let Some(name) = names.get(entry.listed_name().as_ref()) {
                landed.insert(name.as_str(), row);
            }
        }
    }
    let mut found: Vec<usize> = landed.into_values().collect();
    found.sort_unstable();
    let len = rows.len();
    let selection = if selected {
        PaneSelection::Rows { indices: found }
    } else {
        PaneSelection::Range {
            start: 0,
            end: len,
            except: found,
        }
    };
    selection.compact(len)
}

/// `selection`, made in `old`, as rows of `new`: two views of the SAME entries that differ
/// by the hidden-files setting, so one holds the other. A row only `new` shows wasn't
/// selected. Rows are matched by entry, never by name.
pub(crate) fn remap_across_views(
    old: &VisibleRows<'_>,
    new: &VisibleRows<'_>,
    selection: &PaneSelection,
) -> PaneSelection {
    let to_new = |row: usize| old.entry_index_at(row).and_then(|entry| new.row_of_entry(entry));
    let len = new.len();
    match selection {
        PaneSelection::Rows { indices } => {
            PaneSelection::rows(indices.iter().filter_map(|&row| to_new(row))).compact(len)
        }
        PaneSelection::Range { start, end, except } => {
            let mut left_out: Vec<usize> = rows_left_out(*start, *end, except, old.len())
                .filter_map(to_new)
                .collect();
            // One view holds the other, so `new` adds rows exactly when it's the longer one.
            if len > old.len() {
                left_out.extend((0..len).filter(|&row| {
                    new.entry_index_at(row)
                        .is_some_and(|entry| old.row_of_entry(entry).is_none())
                }));
            }
            PaneSelection::Range {
                start: 0,
                end: len,
                except: left_out,
            }
            .normalized()
            .compact(len)
        }
    }
}
