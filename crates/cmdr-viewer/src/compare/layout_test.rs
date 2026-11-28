//! The diff laid out as rows: pairing, fillers, folds, long lines, windows, and the summary.

use proptest::prelude::*;

use super::diff::{LineKeyOptions, diff_lines};
use super::layout::Layout;
use super::text::TextSide;
use super::{
    CompareCell, CompareRow, CompareRowKind, CompareView, LineEnding, ROWS_PER_CALL, ROWS_TEXT_BUDGET, SEGMENT_UTF16,
};
use crate::encoding::FileEncoding;

pub(super) fn side(text: &str) -> TextSide {
    TextSide::from_text(text.to_string(), FileEncoding::Utf8)
}

fn view() -> CompareView {
    CompareView {
        ignore_whitespace: false,
        ignore_line_endings: false,
        show_all: false,
        expanded_folds: Vec::new(),
    }
}

struct Laid {
    left: TextSide,
    right: TextSide,
    layout: Layout,
    view: CompareView,
}

impl Laid {
    /// Every row, asking again from where each call stopped, as the window does.
    fn rows(&self) -> Vec<CompareRow> {
        let mut all = Vec::new();
        loop {
            let chunk = self.window(all.len() as u32, u32::MAX);
            if chunk.is_empty() {
                return all;
            }
            all.extend(chunk);
        }
    }

    fn window(&self, from: u32, count: u32) -> Vec<CompareRow> {
        self.layout
            .rows(&self.left, &self.right, from, count, self.view.ignore_whitespace)
    }

    fn described(&self) -> Vec<String> {
        self.rows().iter().map(describe).collect()
    }
}

fn lay(left: &str, right: &str, view: CompareView) -> Laid {
    let (left, right) = (side(left), side(right));
    let keys = LineKeyOptions {
        ignore_whitespace: view.ignore_whitespace,
        ignore_line_endings: view.ignore_line_endings,
    };
    let ops = diff_lines(&left, &right, keys);
    let layout = Layout::build(&left, &right, &ops, &view);
    Laid {
        left,
        right,
        layout,
        view,
    }
}

fn text_of(cell: &Option<CompareCell>) -> String {
    cell.as_ref().map_or_else(|| "_".to_string(), |cell| cell.text.clone())
}

/// A row as `= left | right`, `~` changed, `-` removed, `+` added, or `fold <id> <hidden>`.
fn describe(row: &CompareRow) -> String {
    let mark = match row.kind {
        CompareRowKind::Equal => "=",
        CompareRowKind::Changed => "~",
        CompareRowKind::Removed => "-",
        CompareRowKind::Added => "+",
        CompareRowKind::Fold => {
            let fold = row.fold.expect("a fold row carries its fold");
            return format!("fold {} {}", fold.fold_id, fold.hidden_lines);
        }
    };
    format!("{mark} {} | {}", text_of(&row.left), text_of(&row.right))
}

fn numbered(count: usize) -> String {
    (0..count).map(|n| format!("line {n}\n")).collect()
}

#[test]
fn identical_files_lay_out_as_equal_rows_with_no_changes() {
    let laid = lay("a\nb\nc\n", "a\nb\nc\n", view());
    assert_eq!(laid.described(), vec!["= a | a", "= b | b", "= c | c"]);
    let summary = laid.layout.summary();
    assert!(summary.identical);
    assert_eq!(summary.changes, 0);
    assert_eq!(summary.total_rows, 3);
    assert!(summary.ruler.iter().all(Option::is_none));
    assert_eq!(laid.layout.find_change(0, true), None);
}

#[test]
fn two_empty_files_are_identical_with_no_rows() {
    let laid = lay("", "", view());
    assert!(laid.layout.summary().identical);
    assert_eq!(laid.layout.summary().total_rows, 0);
    assert!(laid.rows().is_empty());
    assert!(laid.layout.summary().ruler.is_empty());
}

#[test]
fn a_changed_line_pairs_with_its_counterpart() {
    let laid = lay("a\nb\nc\n", "a\nB\nc\n", view());
    assert_eq!(laid.described(), vec!["= a | a", "~ b | B", "= c | c"]);
    let summary = laid.layout.summary();
    assert!(!summary.identical);
    assert_eq!((summary.changes, summary.changed_lines), (1, 1));
    assert_eq!((summary.added_lines, summary.removed_lines), (0, 0));
}

#[test]
fn a_line_replaced_by_more_new_lines_pads_the_left_with_fillers() {
    let laid = lay("a\nx\nc\n", "a\ny1\ny2\ny3\nc\n", view());
    assert_eq!(
        laid.described(),
        vec!["= a | a", "~ x | y1", "+ _ | y2", "+ _ | y3", "= c | c"]
    );
    let summary = laid.layout.summary();
    assert_eq!((summary.changes, summary.changed_lines, summary.added_lines), (1, 1, 2));
    assert_eq!(laid.layout.find_change(0, true), Some(1));
}

#[test]
fn removed_lines_pad_the_right_and_keep_their_line_numbers() {
    let laid = lay("a\nb\nc\nd\n", "a\nd\n", view());
    assert_eq!(laid.described(), vec!["= a | a", "- b | _", "- c | _", "= d | d"]);
    let rows = laid.rows();
    assert_eq!(rows[2].left.as_ref().and_then(|c| c.line_number), Some(2));
    assert_eq!(rows[3].right.as_ref().and_then(|c| c.line_number), Some(1));
    assert_eq!(laid.layout.summary().removed_lines, 2);
}

#[test]
fn ignoring_whitespace_makes_lines_that_differ_in_spaces_and_tabs_equal() {
    let (left, right) = ("int  x = 1;\n\tfoo()\n", "int x=1;\nfoo()\n");
    let strict = lay(left, right, view());
    assert_eq!(strict.layout.summary().changed_lines, 2);

    let relaxed = lay(
        left,
        right,
        CompareView {
            ignore_whitespace: true,
            ..view()
        },
    );
    assert!(relaxed.layout.summary().identical);
    // The rows still show each side's own text.
    assert_eq!(
        relaxed.described(),
        vec!["= int  x = 1; | int x=1;", "= \tfoo() | foo()"]
    );
}

#[test]
fn ignoring_line_endings_makes_crlf_and_lf_equal_and_the_eol_marks_stay() {
    let (left, right) = ("a\r\nb\r\n", "a\nb\n");
    let strict = lay(left, right, view());
    assert_eq!(strict.described(), vec!["~ a | a", "~ b | b"]);
    // Equal text, different endings: no word marks.
    assert!(strict.rows()[0].left.as_ref().expect("a cell").inline.is_empty());

    let relaxed = lay(
        left,
        right,
        CompareView {
            ignore_line_endings: true,
            ..view()
        },
    );
    assert!(relaxed.layout.summary().identical);
    let row = &relaxed.rows()[0];
    assert_eq!(row.left.as_ref().and_then(|c| c.eol), Some(LineEnding::CrLf));
    assert_eq!(row.right.as_ref().and_then(|c| c.eol), Some(LineEnding::Lf));
}

#[test]
fn a_missing_final_line_break_stays_a_difference_even_ignoring_line_endings() {
    let laid = lay(
        "a\nb",
        "a\nb\n",
        CompareView {
            ignore_line_endings: true,
            ..view()
        },
    );
    assert_eq!(laid.described(), vec!["= a | a", "~ b | b"]);
    let row = &laid.rows()[1];
    assert_eq!(row.left.as_ref().and_then(|c| c.eol), Some(LineEnding::None));
}

#[test]
fn long_unchanged_runs_fold_keeping_three_lines_of_context_and_expand_by_id() {
    let left = numbered(20);
    let right = left.replace("line 10\n", "line ten\n");
    let laid = lay(&left, &right, view());
    assert_eq!(
        laid.described(),
        vec![
            "fold 0 7",
            "= line 7 | line 7",
            "= line 8 | line 8",
            "= line 9 | line 9",
            "~ line 10 | line ten",
            "= line 11 | line 11",
            "= line 12 | line 12",
            "= line 13 | line 13",
            "fold 14 6",
        ]
    );
    assert_eq!(laid.layout.summary().total_rows, 9);
    assert_eq!(laid.layout.find_change(0, true), Some(4));

    let expanded = lay(
        &left,
        &right,
        CompareView {
            expanded_folds: vec![14],
            ..view()
        },
    );
    let rows = expanded.described();
    assert_eq!(rows.len(), 1 + 3 + 1 + 9);
    assert_eq!(rows[0], "fold 0 7");
    assert_eq!(rows.last().map(String::as_str), Some("= line 19 | line 19"));

    let all = lay(
        &left,
        &right,
        CompareView {
            show_all: true,
            ..view()
        },
    );
    assert_eq!(all.layout.summary().total_rows, 20);
}

#[test]
fn a_middle_run_folds_between_two_changes_and_a_short_one_doesnt() {
    let left = numbered(30);
    let right = left.replace("line 5\n", "five\n").replace("line 20\n", "twenty\n");
    let laid = lay(
        &left,
        &right,
        CompareView {
            show_all: false,
            ..view()
        },
    );
    let described = laid.described();
    // Lines 6..20 are 14 unchanged lines: 3 + fold of 8 + 3.
    assert!(described.contains(&"fold 9 8".to_string()), "{described:#?}");
    // Lines 0..5 are 5 unchanged lines at the start: too short to fold.
    assert_eq!(described[0], "= line 0 | line 0");
    assert_eq!(laid.layout.summary().changes, 2);
}

#[test]
fn an_identical_long_file_folds_to_one_row() {
    let text = numbered(100);
    let laid = lay(&text, &text, view());
    assert_eq!(laid.described(), vec!["fold 0 100"]);
}

#[test]
fn a_long_line_continues_over_rows_and_its_shorter_pair_gets_fillers() {
    let long_left = "a".repeat(2 * SEGMENT_UTF16 + 5);
    let long_right = format!("{}b", "a".repeat(SEGMENT_UTF16 + 10));
    let laid = lay(
        &format!("x\n{long_left}\ny\n"),
        &format!("x\n{long_right}\ny\n"),
        view(),
    );
    let rows = laid.rows();
    assert_eq!(rows.len(), 1 + 3 + 1);
    let kinds: Vec<_> = rows.iter().map(|r| r.kind).collect();
    assert_eq!(kinds[1..4], [CompareRowKind::Changed; 3]);

    let left: Vec<_> = rows[1..4]
        .iter()
        .map(|r| r.left.clone().expect("left has three rows"))
        .collect();
    assert_eq!(
        left.iter().map(|c| c.text.len()).collect::<Vec<_>>(),
        vec![SEGMENT_UTF16, SEGMENT_UTF16, 5]
    );
    assert_eq!(
        left.iter().map(|c| c.line_number).collect::<Vec<_>>(),
        vec![Some(1), None, None]
    );
    assert_eq!(
        left.iter().map(|c| c.continues).collect::<Vec<_>>(),
        vec![true, true, false]
    );
    assert_eq!(
        left.iter().map(|c| c.eol).collect::<Vec<_>>(),
        vec![None, None, Some(LineEnding::Lf)]
    );

    let right: Vec<_> = rows[1..4].iter().map(|r| r.right.clone()).collect();
    assert!(right[0].as_ref().is_some_and(|c| c.continues));
    assert!(right[1].as_ref().is_some_and(|c| !c.continues && c.text.ends_with('b')));
    assert!(right[2].is_none(), "the shorter side's extra row is a filler");
    assert_eq!(describe(&rows[4]), "= y | y");
}

#[test]
fn a_long_line_never_splits_a_surrogate_pair() {
    let line = format!("{}😀tail", "a".repeat(SEGMENT_UTF16 - 1));
    let laid = lay(
        &format!("{line}\n"),
        "other\n",
        CompareView {
            show_all: true,
            ..view()
        },
    );
    let texts: Vec<_> = laid
        .rows()
        .iter()
        .filter_map(|r| r.left.clone())
        .map(|c| c.text)
        .collect();
    assert_eq!(texts.len(), 2);
    assert_eq!(texts[0].encode_utf16().count(), SEGMENT_UTF16 - 1);
    assert!(texts[1].starts_with('😀'));
}

#[test]
fn inline_marks_on_a_long_line_are_clipped_to_each_row() {
    let base = "w ".repeat(SEGMENT_UTF16); // 40,000 units of "w w w …"
    let left = format!("{base}old\n");
    let right = format!("{base}new\n");
    let laid = lay(&left, &right, view());
    let rows = laid.rows();
    let marks: Vec<_> = rows
        .iter()
        .map(|r| r.left.as_ref().map(|c| c.inline.clone()).unwrap_or_default())
        .collect();
    assert!(marks[0].is_empty() && marks[1].is_empty());
    let last = rows.last().and_then(|r| r.left.clone()).expect("the line's last row");
    assert_eq!(last.text, "old");
    assert_eq!(marks.last().map(Vec::len), Some(1));
    assert_eq!(marks.last().expect("marks")[0].start, 0);
    assert_eq!(marks.last().expect("marks")[0].len, 3);
}

#[test]
fn find_change_steps_between_blocks_and_stops_at_both_ends() {
    let left = numbered(40);
    let right = left
        .replace("line 5\n", "five\n")
        .replace("line 20\n", "twenty\n")
        .replace("line 35\n", "thirty-five\n");
    let laid = lay(
        &left,
        &right,
        CompareView {
            show_all: true,
            ..view()
        },
    );
    assert_eq!(laid.layout.find_change(0, true), Some(5));
    assert_eq!(laid.layout.find_change(5, true), Some(20));
    assert_eq!(laid.layout.find_change(20, true), Some(35));
    assert_eq!(laid.layout.find_change(35, true), None, "no wrap past the last change");
    assert_eq!(laid.layout.find_change(39, false), Some(35));
    assert_eq!(laid.layout.find_change(35, false), Some(20));
    assert_eq!(
        laid.layout.find_change(5, false),
        None,
        "no wrap before the first change"
    );
    assert_eq!(laid.layout.summary().changes, 3);
}

#[test]
fn a_block_of_mixed_kinds_counts_as_one_change() {
    let laid = lay("a\nb\nc\nz\n", "a\nB\nc2\nc3\nz\n", view());
    assert_eq!(laid.layout.summary().changes, 1);
}

#[test]
fn the_ruler_has_at_most_512_buckets_with_the_strongest_kind_in_each() {
    let left = numbered(3000);
    let mut right = left.replace("line 100\n", "changed\n");
    right = right.replace("line 2000\n", "");
    let laid = lay(
        &left,
        &right,
        CompareView {
            show_all: true,
            ..view()
        },
    );
    let ruler = &laid.layout.summary().ruler;
    assert_eq!(ruler.len(), 512);
    assert_eq!(ruler.iter().filter(|b| **b == Some(CompareRowKind::Changed)).count(), 1);
    assert_eq!(ruler.iter().filter(|b| **b == Some(CompareRowKind::Removed)).count(), 1);
    assert_eq!(ruler[100 * 512 / 3000], Some(CompareRowKind::Changed));

    let small = lay("a\nb\n", "a\nc\n", view());
    assert_eq!(small.layout.summary().ruler, vec![None, Some(CompareRowKind::Changed)]);
}

#[test]
fn one_rows_call_answers_a_bounded_page_and_the_rest_comes_from_where_it_stopped() {
    let text = numbered(3000);
    let laid = lay(
        &text,
        &text,
        CompareView {
            show_all: true,
            ..view()
        },
    );
    assert_eq!(laid.window(0, 5000).len(), ROWS_PER_CALL as usize);
    assert_eq!(laid.rows().len(), 3000);

    // Long rows stop the call at the text budget instead.
    let long: String = (0..300)
        .map(|n| format!("{n}{}\n", "x".repeat(SEGMENT_UTF16 - 10)))
        .collect();
    let laid = lay(
        &long,
        &long,
        CompareView {
            show_all: true,
            ..view()
        },
    );
    let page = laid.window(0, 300);
    let bytes: Vec<usize> = page
        .iter()
        .map(|row| {
            [&row.left, &row.right]
                .into_iter()
                .flatten()
                .map(|c| c.text.len())
                .sum()
        })
        .collect();
    let total: usize = bytes.iter().sum();
    assert!(page.len() < 300, "the budget stopped the call early");
    assert!(total >= ROWS_TEXT_BUDGET && total - bytes[bytes.len() - 1] < ROWS_TEXT_BUDGET);
    assert_eq!(laid.rows().len(), 300);
}

/// Lines drawn from a tiny alphabet, so diffs have plenty of equal runs and changes,
/// with the odd long line to exercise continuation rows.
fn file() -> impl Strategy<Value = String> {
    prop::collection::vec(
        prop_oneof![Just("a"), Just("b"), Just("c"), Just("d"), Just("LONG")],
        0..40,
    )
    .prop_map(|lines| {
        lines
            .iter()
            .map(|line| {
                if *line == "LONG" {
                    format!("{}\n", "x".repeat(SEGMENT_UTF16 + 3))
                } else {
                    format!("{line}\n")
                }
            })
            .collect()
    })
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(64))]

    /// Any window of rows equals the same slice of the whole layout, so the window can
    /// fetch rows in whatever pieces it scrolls to.
    #[test]
    fn any_window_of_rows_equals_that_slice_of_the_full_layout(
        left in file(),
        right in file(),
        show_all in any::<bool>(),
        from in 0u32..60,
        count in 0u32..60,
    ) {
        let laid = lay(&left, &right, CompareView { show_all, ..view() });
        let full = serde_json::to_value(laid.rows()).expect("serializes");
        let full = full.as_array().expect("an array");
        prop_assert_eq!(full.len() as u32, laid.layout.summary().total_rows);
        let window = serde_json::to_value(laid.window(from, count)).expect("serializes");
        let start = (from as usize).min(full.len());
        let end = (from as usize + count as usize).min(full.len());
        prop_assert_eq!(window.as_array().expect("an array").as_slice(), &full[start..end]);
    }

    /// With everything shown, every line of each side appears once, in order, on a row
    /// that starts it.
    #[test]
    fn showing_all_lists_every_line_of_both_sides_once_in_order(left in file(), right in file()) {
        let laid = lay(&left, &right, CompareView { show_all: true, ..view() });
        let rows = laid.rows();
        let numbers = |pick: fn(&CompareRow) -> &Option<CompareCell>| -> Vec<u32> {
            rows.iter().filter_map(|row| pick(row).as_ref().and_then(|c| c.line_number)).collect()
        };
        prop_assert_eq!(numbers(|r| &r.left), (0..laid.left.len() as u32).collect::<Vec<_>>());
        prop_assert_eq!(numbers(|r| &r.right), (0..laid.right.len() as u32).collect::<Vec<_>>());
    }
}
