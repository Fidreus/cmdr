//! The compare window's wire vocabulary: what `compare_*` commands take and answer.
//!
//! This file is the contract between the Rust core (`compare/`), the IPC layer
//! (`apps/desktop/src-tauri/src/commands/file_compare.rs`), and the compare window
//! (`apps/desktop/src/routes/compare/`). Every text offset is UTF-16 code units, like
//! `SearchMatch`, so the frontend slices JS strings with them directly.

use serde::{Deserialize, Serialize};

use crate::ViewerError;
use crate::encoding::FileEncoding;

/// Which side of the compare a value belongs to.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub enum CompareSide {
    Left,
    Right,
}

/// What the person asked for. `Auto` diffs text and falls back to bytes when either
/// side is binary; `Bytes` skips the text diff (offered when text is over the cap).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub enum CompareMode {
    Auto,
    Bytes,
}

/// How the text diff is computed and laid out. Changing these re-lays out (and,
/// for the two `ignore_*` flags, re-diffs) in Rust.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct CompareView {
    /// Lines that differ only in spaces and tabs count as equal.
    pub ignore_whitespace: bool,
    /// A CRLF line and an LF line with the same text count as equal.
    pub ignore_line_endings: bool,
    /// Show every unchanged line instead of folding long unchanged runs.
    pub show_all: bool,
    /// Folds the person expanded, by `CompareFold::fold_id`.
    pub expanded_folds: Vec<u32>,
}

/// Which comparison ran.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub enum CompareKind {
    Text,
    Bytes,
}

/// One side's facts, for the toolbar.
#[derive(Debug, Clone, Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct CompareFileInfo {
    pub file_name: String,
    pub total_bytes: u64,
    /// The encoding the text was decoded with (`None` for a byte compare).
    pub encoding: Option<FileEncoding>,
}

/// A text compare's shape after layout.
#[derive(Debug, Clone, Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct CompareLayout {
    /// Display rows (aligned pairs, fillers, and fold rows) the window scrolls over.
    pub total_rows: u32,
    /// Both sides decode to the same lines (after the `ignore_*` options).
    pub identical: bool,
    /// Change blocks (a run of added, removed, or changed rows counts once).
    pub changes: u32,
    pub added_lines: u32,
    pub removed_lines: u32,
    /// Lines on each side that changed (both sides of a `changed` pair).
    pub changed_lines: u32,
    /// The overview strip: at most 512 buckets, top to bottom, each the strongest
    /// change kind in that slice of rows (`None` for all equal).
    pub ruler: Vec<Option<CompareRowKind>>,
}

/// A byte compare's answer.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct ByteVerdict {
    pub left_size: u64,
    pub right_size: u64,
    /// The first offset where the bytes differ, within the shorter file. `None`
    /// when the common prefix is identical (the files are identical if the sizes
    /// match too).
    pub first_difference: Option<u64>,
}

/// What `compare_open` answers.
#[derive(Debug, Clone, Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct CompareOpenResult {
    pub session_id: String,
    pub kind: CompareKind,
    pub left: CompareFileInfo,
    pub right: CompareFileInfo,
    /// Set for `CompareKind::Text`.
    pub layout: Option<CompareLayout>,
    /// Set for `CompareKind::Bytes`.
    pub bytes: Option<ByteVerdict>,
}

/// What one display row is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub enum CompareRowKind {
    Equal,
    /// Only on the right; the left cell is a filler.
    Added,
    /// Only on the left; the right cell is a filler.
    Removed,
    /// A pair that differs; `inline` marks the words that changed.
    Changed,
    /// A folded run of unchanged lines (`fold` is set, both cells are `None`).
    Fold,
}

/// A changed stretch within a cell's text, in UTF-16 code units.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct InlineRange {
    pub start: u32,
    pub len: u32,
}

/// How a source line ended, so a difference in line endings alone stays visible.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub enum LineEnding {
    Lf,
    CrLf,
    /// The file's last line, with no line break after it.
    None,
}

/// One side of a display row. `None` on the wire is a filler.
#[derive(Debug, Clone, Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct CompareCell {
    /// 0-based source line, as `ViewerRow::line_number`; `None` on a continuation row.
    pub line_number: Option<u32>,
    /// The row's text, without its line break. A long line splits into rows of at
    /// most 20,000 UTF-16 units; `continues` marks every row but the last.
    pub text: String,
    pub inline: Vec<InlineRange>,
    pub continues: bool,
    /// Set on the line's last row only.
    pub eol: Option<LineEnding>,
}

/// A folded run of unchanged lines.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct CompareFold {
    pub fold_id: u32,
    pub hidden_lines: u32,
}

/// One aligned display row.
#[derive(Debug, Clone, Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct CompareRow {
    pub kind: CompareRowKind,
    pub left: Option<CompareCell>,
    pub right: Option<CompareCell>,
    pub fold: Option<CompareFold>,
}

/// A window of display rows.
#[derive(Debug, Clone, Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct CompareRowsChunk {
    pub first_row: u32,
    pub rows: Vec<CompareRow>,
}

/// Why a compare couldn't open or answer. The frontend branches on `kind`, ❌ never
/// on a message.
#[derive(Debug, Clone, Serialize, specta::Type)]
#[serde(tag = "kind", rename_all = "camelCase", rename_all_fields = "camelCase")]
pub enum CompareError {
    /// One side couldn't be opened or read, for the viewer's own typed reason
    /// (`NeedsPassword`, `TooLargeToPreview`, `NotFound`, …).
    Side {
        side: CompareSide,
        error: ViewerError,
    },
    /// A side is too big for the text diff. The window offers the byte compare.
    TooLargeForText {
        side: CompareSide,
        size: u64,
        lines: Option<u64>,
        max_bytes: u64,
        max_lines: u64,
    },
    SessionNotFound {
        session_id: String,
    },
    Cancelled,
    TimedOut,
    /// A pull got no bytes for the stall limit.
    StoppedResponding,
}

/// How far an open has got, for the window's progress panel. The app wraps it in
/// its own event (`CompareOpenProgress`), so no type here shares that name.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, specta::Type)]
#[serde(tag = "stage", rename_all = "camelCase", rename_all_fields = "camelCase")]
pub enum CompareProgress {
    /// Opening (or pulling) one side.
    Opening {
        side: CompareSide,
        bytes_done: u64,
        bytes_total: Option<u64>,
    },
    /// Reading one side's text.
    Reading {
        side: CompareSide,
        bytes_done: u64,
        bytes_total: u64,
    },
    Diffing,
    /// Scanning both sides byte for byte.
    Scanning {
        bytes_done: u64,
        bytes_total: u64,
    },
}
