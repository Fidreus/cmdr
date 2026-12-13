//! A pane's selection as the frontend sends it: either the selected rows, or "every row in a
//! range except these". The frontend sends whichever list is shorter
//! (`IndexSelection.toMirror()`), so ⌘A over 200k rows, then a cursor move or one deselection
//! under it, cost a few numbers on the wire, not 200k indices.
//!
//! Readers ask what they need (`len`, `contains`, the rows inside a window, a tally over the
//! range) and don't expand the range. The one reader that does, `to_indices`, is for a caller
//! that needs every selected row's path anyway (a Services hand-off, at the click).
//!
//! Row numbers are the SENDER's: the pane-state mirror sends the pane's global rows (`..`
//! included), while `get_listing_stats`, the Services push, the re-sort, and the hidden-files
//! toggle send backend rows (`..` taken out by the frontend's `toBackendSelection`).

use serde::{Deserialize, Serialize};

/// Which rows of a pane are selected, in the sender's row numbers (see the module doc).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(tag = "kind", rename_all = "camelCase", rename_all_fields = "camelCase")]
pub enum PaneSelection {
    /// Exactly these rows.
    Rows {
        /// The selected rows; ascending and unique once `normalized`.
        indices: Vec<usize>,
    },
    /// Every row in `[start, end)` except `except`: the frontend's "all except" shape (⌘A,
    /// then some rows deselected). `except` is ascending, unique, and inside the range once
    /// `normalized`.
    Range {
        /// The range's first row.
        start: usize,
        /// One past the range's last row.
        end: usize,
        /// The rows in the range that aren't selected.
        except: Vec<usize>,
    },
}

impl Default for PaneSelection {
    fn default() -> Self {
        Self::Rows { indices: Vec::new() }
    }
}

impl PaneSelection {
    /// Exactly these rows, normalized.
    pub fn rows(indices: impl IntoIterator<Item = usize>) -> Self {
        Self::Rows {
            indices: indices.into_iter().collect(),
        }
        .normalized()
    }

    /// The same selection with its lists sorted and deduplicated, and `except` clipped to its
    /// range, so `len` and `contains` can trust them. The store calls this on every push.
    pub fn normalized(self) -> Self {
        match self {
            Self::Rows { mut indices } => {
                indices.sort_unstable();
                indices.dedup();
                Self::Rows { indices }
            }
            Self::Range { start, end, mut except } => {
                except.retain(|&i| i >= start && i < end);
                except.sort_unstable();
                except.dedup();
                Self::Range { start, end, except }
            }
        }
    }

    /// How many rows are selected.
    pub fn len(&self) -> usize {
        match self {
            Self::Rows { indices } => indices.len(),
            Self::Range { start, end, except } => end.saturating_sub(*start).saturating_sub(except.len()),
        }
    }

    /// Whether no row is selected.
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// Whether row `index` is selected. Trusts `normalized` lists.
    pub fn contains(&self, index: usize) -> bool {
        match self {
            Self::Rows { indices } => indices.binary_search(&index).is_ok(),
            Self::Range { start, end, except } => {
                index >= *start && index < *end && except.binary_search(&index).is_err()
            }
        }
    }

    /// How many selected rows fall in `[lo, hi)`. Equal to `len()` exactly when the whole
    /// selection sits inside that window.
    pub fn count_within(&self, lo: usize, hi: usize) -> usize {
        match self {
            Self::Rows { indices } => indices.iter().filter(|&&i| i >= lo && i < hi).count(),
            Self::Range { start, end, except } => {
                let (a, b) = ((*start).max(lo), (*end).min(hi));
                if a >= b {
                    return 0;
                }
                let excepted = except.partition_point(|&i| i < b) - except.partition_point(|&i| i < a);
                b - a - excepted
            }
        }
    }

    /// The selected rows in `[lo, hi)`, ascending. Bounded by the window, never by the range.
    pub fn iter_within(&self, lo: usize, hi: usize) -> impl Iterator<Item = usize> + '_ {
        (lo..hi).filter(move |&i| self.contains(i))
    }

    /// Every selected row, ascending. Expands a range, so only for a caller that needs each
    /// selected row anyway; trusts `normalized` lists.
    pub fn to_indices(&self) -> Vec<usize> {
        match self {
            Self::Rows { indices } => indices.clone(),
            Self::Range { start, end, .. } => self.iter_within(*start, *end).collect(),
        }
    }

    /// Whether every selected row sits in `[lo, hi)`: what a reader resolving the selection
    /// through the loaded window needs before it can trust that window.
    pub fn is_within(&self, lo: usize, hi: usize) -> bool {
        self.count_within(lo, hi) == self.len()
    }

    /// The same selection over rows `[0, len)`, in whichever shape lists fewer rows, the way
    /// the frontend's `toMirror` picks: a range and its exceptions while the exceptions are
    /// no more than the selected rows, else the rows. What a re-sort or the hidden-files
    /// toggle answers with, so ⌘A plus a deselection stays a few numbers on the way back.
    /// Trusts `normalized` lists inside `[0, len)`.
    pub fn compact(self, len: usize) -> Self {
        match self {
            Self::Rows { indices } if !indices.is_empty() && len.saturating_sub(indices.len()) <= indices.len() => {
                let mut except = Vec::with_capacity(len.saturating_sub(indices.len()));
                let mut selected = indices.iter().copied().peekable();
                for row in 0..len {
                    if selected.next_if_eq(&row).is_none() {
                        except.push(row);
                    }
                }
                Self::Range {
                    start: 0,
                    end: len,
                    except,
                }
            }
            Self::Range { ref except, .. } if except.len() > self.len() => Self::Rows {
                indices: self.to_indices(),
            },
            other => other,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn range(start: usize, end: usize, except: &[usize]) -> PaneSelection {
        PaneSelection::Range {
            start,
            end,
            except: except.to_vec(),
        }
        .normalized()
    }

    #[test]
    fn a_range_counts_and_answers_without_expanding() {
        let selection = range(1, 200_001, &[5, 7]);
        assert_eq!(selection.len(), 199_998);
        assert!(selection.contains(1) && selection.contains(6) && selection.contains(200_000));
        assert!(!selection.contains(0) && !selection.contains(5) && !selection.contains(200_001));
    }

    #[test]
    fn count_within_subtracts_only_the_exceptions_inside_the_window() {
        let selection = range(1, 200_001, &[5, 7, 150_000]);
        assert_eq!(selection.count_within(0, 10), 7); // 1..10 minus 5 and 7
        assert_eq!(selection.count_within(200_000, 300_000), 1);
        assert_eq!(selection.count_within(300_000, 300_100), 0);
        assert!(!selection.is_within(0, 100));
        assert!(range(10, 20, &[]).is_within(0, 100));
    }

    #[test]
    fn iter_within_lists_the_window_rows_only() {
        let selection = range(1, 200_001, &[3]);
        assert_eq!(selection.iter_within(0, 6).collect::<Vec<_>>(), vec![1, 2, 4, 5]);
        let rows = PaneSelection::Rows {
            indices: vec![9, 2, 2, 40],
        }
        .normalized();
        assert_eq!(rows.len(), 3);
        assert_eq!(rows.iter_within(0, 10).collect::<Vec<_>>(), vec![2, 9]);
        assert!(!rows.is_within(0, 10));
    }

    #[test]
    fn to_indices_lists_every_selected_row() {
        assert_eq!(range(2, 7, &[4]).to_indices(), vec![2, 3, 5, 6]);
        assert_eq!(PaneSelection::rows([9, 1, 9]).to_indices(), vec![1, 9]);
    }

    #[test]
    fn normalized_clips_exceptions_to_the_range() {
        let selection = range(10, 20, &[25, 12, 12, 3]);
        assert_eq!(
            selection,
            PaneSelection::Range {
                start: 10,
                end: 20,
                except: vec![12]
            }
        );
        assert_eq!(selection.len(), 9);
    }

    #[test]
    fn compact_picks_the_shorter_shape_for_the_same_rows() {
        // Most rows selected: a range and the few left out.
        let mostly = PaneSelection::rows((0..10).filter(|&i| i != 4)).compact(10);
        assert_eq!(mostly, range(0, 10, &[4]));
        // Few rows selected: stays rows.
        assert_eq!(PaneSelection::rows([2, 5]).compact(10), PaneSelection::rows([2, 5]));
        // A range whose exceptions outnumber its rows turns into those rows.
        assert_eq!(
            range(0, 10, &[0, 1, 2, 3, 4, 5, 6]).compact(10),
            PaneSelection::rows([7, 8, 9])
        );
        // A short range stays as it is, and nothing selected stays empty rows.
        assert_eq!(range(0, 200_000, &[7]).compact(200_000), range(0, 200_000, &[7]));
        assert_eq!(PaneSelection::default().compact(0), PaneSelection::default());
    }

    #[test]
    fn deserializes_the_frontend_shapes() {
        let rows: PaneSelection = serde_json::from_str(r#"{"kind":"rows","indices":[1,3]}"#).unwrap();
        assert_eq!(rows, PaneSelection::Rows { indices: vec![1, 3] });
        let all: PaneSelection = serde_json::from_str(r#"{"kind":"range","start":1,"end":5,"except":[2]}"#).unwrap();
        assert_eq!(all.len(), 3);
        assert!(PaneSelection::default().is_empty());
    }
}
