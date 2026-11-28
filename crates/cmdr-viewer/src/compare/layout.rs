//! A line diff laid out as the rows the compare window scrolls over.
//!
//! The diff's ops become aligned line pairs: a replaced run pairs its lines 1:1 as
//! `Changed`, and what one side has left over shows as `Removed` or `Added` against a
//! filler. A long unchanged run folds to one row, keeping [`CONTEXT_LINES`] of context
//! next to each change. A line longer than [`SEGMENT_UTF16`] units continues over more
//! rows, and its pair gets the same number of rows (fillers on the shorter side), so
//! the two columns stay aligned.
//!
//! The layout is held as RUNS (consecutive lines of one kind), not one entry per row:
//! a run of single-row lines is one entry, and each multi-row line is a run of its own.
//! `starts` holds each run's first row, so finding a row is a binary search.

use std::collections::HashSet;

use super::diff::Op;
use super::inline::{InlineMarks, inline_marks};
use super::text::TextSide;
use super::{
    CONTEXT_LINES, CompareCell, CompareFold, CompareLayout, CompareRow, CompareRowKind, CompareView, InlineRange,
    ROWS_PER_CALL, ROWS_TEXT_BUDGET, SEGMENT_UTF16,
};

/// The most buckets the overview strip has.
const RULER_BUCKETS: u64 = 512;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum RunKind {
    Equal,
    Changed,
    Removed,
    Added,
    Fold,
}

impl RunKind {
    fn is_change(self) -> bool {
        matches!(self, Self::Changed | Self::Removed | Self::Added)
    }

    fn has_left(self) -> bool {
        matches!(self, Self::Equal | Self::Changed | Self::Removed)
    }

    fn has_right(self) -> bool {
        matches!(self, Self::Equal | Self::Changed | Self::Added)
    }

    fn row_kind(self) -> CompareRowKind {
        match self {
            Self::Equal => CompareRowKind::Equal,
            Self::Changed => CompareRowKind::Changed,
            Self::Removed => CompareRowKind::Removed,
            Self::Added => CompareRowKind::Added,
            Self::Fold => CompareRowKind::Fold,
        }
    }
}

/// Consecutive lines of one kind. A fold's `len` is the lines it hides.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Run {
    kind: RunKind,
    left: u32,
    right: u32,
    len: u32,
    /// Rows each line takes: 1, or for a run holding one long line, that line's rows.
    rows_per_line: u32,
}

impl Run {
    fn rows(&self) -> u32 {
        match self.kind {
            RunKind::Fold => 1,
            _ => self.len * self.rows_per_line,
        }
    }

    /// A fold's id: the first left line it hides, unique and stable for one diff.
    fn fold_id(&self) -> u32 {
        self.left
    }
}

/// A text compare's rows.
pub(crate) struct Layout {
    runs: Vec<Run>,
    /// Each run's first row.
    starts: Vec<u32>,
    total_rows: u32,
    /// Each change block's first row, ascending.
    blocks: Vec<u32>,
    summary: CompareLayout,
}

/// One stretch of the diff at line level, before folding.
#[derive(Debug, Clone, Copy)]
struct Group {
    kind: RunKind,
    left: u32,
    right: u32,
    len: u32,
}

impl Layout {
    /// Lays out `ops` (a diff of `left` against `right`) for `view`.
    pub fn build(left: &TextSide, right: &TextSide, ops: &[Op], view: &CompareView) -> Self {
        let groups = groups_of(ops);
        let expanded: HashSet<u32> = view.expanded_folds.iter().copied().collect();
        let folded = fold(&groups, view.show_all, &expanded);
        let mut runs = Vec::new();
        for group in &folded {
            push_group(&mut runs, group, left, right);
        }
        Self::from_runs(runs, &groups)
    }

    fn from_runs(runs: Vec<Run>, groups: &[Group]) -> Self {
        let mut starts = Vec::with_capacity(runs.len());
        let mut blocks = Vec::new();
        let mut row = 0u32;
        let mut previous_was_change = false;
        for run in &runs {
            starts.push(row);
            let is_change = run.kind.is_change();
            if is_change && !previous_was_change {
                blocks.push(row);
            }
            previous_was_change = is_change;
            row += run.rows();
        }
        let summary = summarize(groups, &runs, &starts, row, blocks.len() as u32);
        Self {
            runs,
            starts,
            total_rows: row,
            blocks,
            summary,
        }
    }

    pub fn summary(&self) -> &CompareLayout {
        &self.summary
    }

    /// Up to `count` rows from `from`, at most [`ROWS_PER_CALL`] and stopping once the
    /// rows hold [`ROWS_TEXT_BUDGET`] of text (always at least one row): the caller asks
    /// again from where this stopped. `ignore_whitespace` keeps whitespace-only word
    /// changes unmarked, as the line diff already did.
    pub fn rows(
        &self,
        left: &TextSide,
        right: &TextSide,
        from: u32,
        count: u32,
        ignore_whitespace: bool,
    ) -> Vec<CompareRow> {
        let end = from.saturating_add(count.min(ROWS_PER_CALL)).min(self.total_rows);
        if from >= end {
            return Vec::new();
        }
        let serve = Serve {
            left,
            right,
            ignore_whitespace,
        };
        let mut out = Vec::with_capacity((end - from) as usize);
        let mut cache = MarksCache::default();
        let mut text_bytes = 0usize;
        let mut index = self.starts.partition_point(|&start| start <= from) - 1;
        let mut row = from;
        while row < end && text_bytes < ROWS_TEXT_BUDGET {
            if row == self.starts[index] + self.runs[index].rows() {
                index += 1;
            }
            let served = serve.row(&self.runs[index], row - self.starts[index], &mut cache);
            text_bytes += served.text_len();
            out.push(served);
            row += 1;
        }
        out
    }

    /// The first row of the next change block after `from_row` (`forward`), or of the
    /// nearest one before it. `None` past the last or before the first: no wrapping.
    pub fn find_change(&self, from_row: u32, forward: bool) -> Option<u32> {
        if forward {
            let next = self.blocks.partition_point(|&start| start <= from_row);
            self.blocks.get(next).copied()
        } else {
            let before = self.blocks.partition_point(|&start| start < from_row);
            before.checked_sub(1).map(|index| self.blocks[index])
        }
    }
}

/// The ops as line groups: a replaced run pairs 1:1 and leaves the rest added or removed,
/// and so does a removed run next to an added one.
fn groups_of(ops: &[Op]) -> Vec<Group> {
    let mut groups = Vec::new();
    let mut index = 0;
    while index < ops.len() {
        let (op, consumed) = merged_op(ops, index);
        push_op_groups(&mut groups, op);
        index += consumed;
    }
    groups
}

/// The op at `index`, with an adjacent removed/added pair merged into one replace.
fn merged_op(ops: &[Op], index: usize) -> (Op, usize) {
    match (ops[index], ops.get(index + 1)) {
        (Op::Removed { left, len }, Some(&Op::Added { right, len: added })) => (
            Op::Replaced {
                left,
                left_len: len,
                right,
                right_len: added,
            },
            2,
        ),
        (Op::Added { right, len }, Some(&Op::Removed { left, len: removed })) => (
            Op::Replaced {
                left,
                left_len: removed,
                right,
                right_len: len,
            },
            2,
        ),
        (op, _) => (op, 1),
    }
}

fn push_op_groups(groups: &mut Vec<Group>, op: Op) {
    let group = |kind, left: usize, right: usize, len: usize| Group {
        kind,
        left: left as u32,
        right: right as u32,
        len: len as u32,
    };
    match op {
        Op::Equal { left, right, len } => groups.push(group(RunKind::Equal, left, right, len)),
        Op::Removed { left, len } => groups.push(group(RunKind::Removed, left, 0, len)),
        Op::Added { right, len } => groups.push(group(RunKind::Added, 0, right, len)),
        Op::Replaced {
            left,
            left_len,
            right,
            right_len,
        } => {
            let paired = left_len.min(right_len);
            if paired > 0 {
                groups.push(group(RunKind::Changed, left, right, paired));
            }
            if left_len > paired {
                groups.push(group(RunKind::Removed, left + paired, 0, left_len - paired));
            }
            if right_len > paired {
                groups.push(group(RunKind::Added, 0, right + paired, right_len - paired));
            }
        }
    }
}

/// Folds each unchanged run longer than `2 * CONTEXT_LINES + 1`, keeping the context
/// lines that border a change (none before the file's first line or after its last).
fn fold(groups: &[Group], show_all: bool, expanded: &HashSet<u32>) -> Vec<Group> {
    let mut out = Vec::with_capacity(groups.len());
    let last = groups.len().saturating_sub(1);
    for (index, group) in groups.iter().enumerate() {
        if show_all || group.kind != RunKind::Equal || group.len <= 2 * CONTEXT_LINES + 1 {
            out.push(*group);
            continue;
        }
        let lead = if index == 0 { 0 } else { CONTEXT_LINES };
        let trail = if index == last { 0 } else { CONTEXT_LINES };
        let hidden = group.len - lead - trail;
        if expanded.contains(&(group.left + lead)) {
            out.push(*group);
            continue;
        }
        let part = |offset: u32, len: u32, kind: RunKind| Group {
            kind,
            left: group.left + offset,
            right: group.right + offset,
            len,
        };
        out.extend(
            [
                part(0, lead, RunKind::Equal),
                part(lead, hidden, RunKind::Fold),
                part(lead + hidden, trail, RunKind::Equal),
            ]
            .into_iter()
            .filter(|part| part.len > 0),
        );
    }
    out
}

/// Appends `group`'s lines as runs: single-row lines extend one run, and each long line
/// gets a run of its own.
fn push_group(runs: &mut Vec<Run>, group: &Group, left: &TextSide, right: &TextSide) {
    if group.kind == RunKind::Fold {
        runs.push(Run {
            kind: RunKind::Fold,
            left: group.left,
            right: group.right,
            len: group.len,
            rows_per_line: 1,
        });
        return;
    }
    for offset in 0..group.len {
        let left_rows = if group.kind.has_left() {
            segment_count(left.line((group.left + offset) as usize))
        } else {
            1
        };
        let right_rows = if group.kind.has_right() {
            segment_count(right.line((group.right + offset) as usize))
        } else {
            1
        };
        push_line(runs, group, offset, left_rows.max(right_rows));
    }
}

fn push_line(runs: &mut Vec<Run>, group: &Group, offset: u32, rows: u32) {
    if rows == 1
        && let Some(run) = runs.last_mut()
        && run.kind == group.kind
        && run.rows_per_line == 1
        && run.left + run.len == group.left + offset
        && run.right + run.len == group.right + offset
    {
        run.len += 1;
        return;
    }
    runs.push(Run {
        kind: group.kind,
        left: group.left + offset,
        right: group.right + offset,
        len: 1,
        rows_per_line: rows,
    });
}

fn summarize(groups: &[Group], runs: &[Run], starts: &[u32], total_rows: u32, changes: u32) -> CompareLayout {
    let lines_of = |kind: RunKind| groups.iter().filter(|g| g.kind == kind).map(|g| g.len).sum::<u32>();
    CompareLayout {
        total_rows,
        identical: groups.iter().all(|g| g.kind == RunKind::Equal),
        changes,
        added_lines: lines_of(RunKind::Added),
        removed_lines: lines_of(RunKind::Removed),
        changed_lines: lines_of(RunKind::Changed),
        ruler: ruler(runs, starts, total_rows),
    }
}

/// At most [`RULER_BUCKETS`] buckets over the rows, each the strongest change in its
/// slice: `Changed` over `Removed` / `Added` (the first seen wins a tie), nothing for
/// unchanged and folded rows.
fn ruler(runs: &[Run], starts: &[u32], total_rows: u32) -> Vec<Option<CompareRowKind>> {
    let buckets = u64::from(total_rows).min(RULER_BUCKETS);
    let mut out = vec![None; buckets as usize];
    let bucket_of = |row: u32| (u64::from(row) * buckets / u64::from(total_rows)) as usize;
    for (run, &start) in runs.iter().zip(starts) {
        if !run.kind.is_change() {
            continue;
        }
        let kind = run.kind.row_kind();
        for slot in &mut out[bucket_of(start)..=bucket_of(start + run.rows() - 1)] {
            if strength(kind) > slot.map_or(0, strength) {
                *slot = Some(kind);
            }
        }
    }
    out
}

fn strength(kind: CompareRowKind) -> u8 {
    match kind {
        CompareRowKind::Changed => 2,
        CompareRowKind::Removed | CompareRowKind::Added => 1,
        CompareRowKind::Equal | CompareRowKind::Fold => 0,
    }
}

/// How many rows `text` takes.
fn segment_count(text: &str) -> u32 {
    // A UTF-8 byte is at most one UTF-16 unit, so a short line needs no walk.
    if text.len() <= SEGMENT_UTF16 {
        return 1;
    }
    segments(text).len() as u32
}

/// One row's slice of a line: its bytes, and where it starts in UTF-16 units.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Segment {
    byte_start: usize,
    byte_end: usize,
    utf16_start: usize,
    utf16_end: usize,
}

/// `text` cut into rows of at most [`SEGMENT_UTF16`] units, never inside a surrogate pair.
/// An empty line is one empty row.
fn segments(text: &str) -> Vec<Segment> {
    let mut out = Vec::new();
    let mut current = Segment {
        byte_start: 0,
        byte_end: 0,
        utf16_start: 0,
        utf16_end: 0,
    };
    for (byte, ch) in text.char_indices() {
        let units = ch.len_utf16();
        if current.utf16_end - current.utf16_start + units > SEGMENT_UTF16 {
            out.push(current);
            current = Segment {
                byte_start: byte,
                byte_end: byte,
                utf16_start: current.utf16_end,
                utf16_end: current.utf16_end,
            };
        }
        current.byte_end = byte + ch.len_utf8();
        current.utf16_end += units;
    }
    out.push(current);
    out
}

/// The last changed pair's marks, so a long line served over several rows is diffed once.
#[derive(Default)]
struct MarksCache {
    pair: Option<(u32, u32)>,
    marks: InlineMarks,
}

impl CompareRow {
    /// The bytes of text the row carries, for the rows call's budget.
    fn text_len(&self) -> usize {
        [&self.left, &self.right]
            .into_iter()
            .flatten()
            .map(|cell| cell.text.len())
            .sum()
    }
}

/// What serving rows needs besides the layout.
struct Serve<'a> {
    left: &'a TextSide,
    right: &'a TextSide,
    ignore_whitespace: bool,
}

impl Serve<'_> {
    /// The row `offset` rows into `run`.
    fn row(&self, run: &Run, offset: u32, cache: &mut MarksCache) -> CompareRow {
        if run.kind == RunKind::Fold {
            return CompareRow {
                kind: CompareRowKind::Fold,
                left: None,
                right: None,
                fold: Some(CompareFold {
                    fold_id: run.fold_id(),
                    hidden_lines: run.len,
                }),
            };
        }
        let line = offset / run.rows_per_line;
        let segment = (offset % run.rows_per_line) as usize;
        let (left_line, right_line) = (run.left + line, run.right + line);
        if run.kind == RunKind::Changed && cache.pair != Some((left_line, right_line)) {
            cache.marks = inline_marks(
                self.left.line(left_line as usize),
                self.right.line(right_line as usize),
                self.ignore_whitespace,
            );
            cache.pair = Some((left_line, right_line));
        }
        let marks = (run.kind == RunKind::Changed).then_some(&cache.marks);
        CompareRow {
            kind: run.kind.row_kind(),
            left: run
                .kind
                .has_left()
                .then(|| cell(self.left, left_line, segment, marks.map(|m| m.left.as_slice())))
                .flatten(),
            right: run
                .kind
                .has_right()
                .then(|| cell(self.right, right_line, segment, marks.map(|m| m.right.as_slice())))
                .flatten(),
            fold: None,
        }
    }
}

/// Row `segment` of `side`'s line `line`, or `None` (a filler) when the line is shorter
/// than its pair and has no such row.
fn cell(side: &TextSide, line: u32, segment: usize, marks: Option<&[InlineRange]>) -> Option<CompareCell> {
    let text = side.line(line as usize);
    let pieces = if text.len() <= SEGMENT_UTF16 {
        vec![Segment {
            byte_start: 0,
            byte_end: text.len(),
            utf16_start: 0,
            utf16_end: 0,
        }]
    } else {
        segments(text)
    };
    let piece = *pieces.get(segment)?;
    let last = segment + 1 == pieces.len();
    Some(CompareCell {
        line_number: (segment == 0).then_some(line),
        text: text[piece.byte_start..piece.byte_end].to_string(),
        inline: marks.map_or_else(Vec::new, |marks| clip(marks, &piece, pieces.len() == 1)),
        continues: !last,
        eol: last.then(|| side.ending(line as usize)),
    })
}

/// The marks that fall inside `piece`, relative to its start. A one-row line keeps them
/// as they are.
fn clip(marks: &[InlineRange], piece: &Segment, whole_line: bool) -> Vec<InlineRange> {
    if whole_line {
        return marks.to_vec();
    }
    let (from, to) = (piece.utf16_start as u32, piece.utf16_end as u32);
    marks
        .iter()
        .filter_map(|mark| {
            let start = mark.start.max(from);
            let end = (mark.start + mark.len).min(to);
            (start < end).then(|| InlineRange {
                start: start - from,
                len: end - start,
            })
        })
        .collect()
}
