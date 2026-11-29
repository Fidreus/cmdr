//! Compare by content (#1135): two files side by side, aligned line by line with the
//! changed words marked, or scanned byte for byte when either is binary.
//!
//! A compare is a session of its own, beside the viewer's (`session.rs`), opened per
//! compare window and freed by the same `close_session` choke point. The pieces:
//!
//! - `open.rs`: one side's file, opened the way a text session opens it.
//! - `text.rs`: a side read whole, decoded, and split into lines.
//! - `diff.rs`: the line diff (the only file that names `similar`).
//! - `layout.rs`: the diff as aligned display rows, folds, the ruler, and the summary.
//! - `inline.rs`: the changed words of one changed pair, in UTF-16 units.
//! - `bytes.rs`: the byte scan.
//! - `session.rs`: the `Viewer` methods and the compare session itself.
//!
//! `DETAILS.md` § "Compare by content" has the flow and the decisions.

mod bytes;
mod diff;
mod inline;
mod layout;
mod open;
pub(crate) mod session;
mod text;
mod types;

#[cfg(test)]
mod bench;
#[cfg(test)]
mod bytes_test;
#[cfg(test)]
mod diff_test;
#[cfg(test)]
mod inline_test;
#[cfg(test)]
mod layout_test;
#[cfg(test)]
mod session_test;
#[cfg(test)]
mod text_test;

use std::time::Duration;

pub use bytes::first_difference;
pub use session::{CompareOpenWatch, CompareRequest};
pub use types::*;

/// The biggest side the text diff reads whole. Past it the window offers the byte scan.
pub(crate) const TEXT_COMPARE_MAX_BYTES: u64 = 50 * 1024 * 1024;

/// The most lines a side may have for the text diff.
pub(crate) const TEXT_COMPARE_MAX_LINES: u64 = 1_000_000;

/// Unchanged lines kept visible on each side of a change when a long unchanged run folds.
pub(crate) const CONTEXT_LINES: u32 = 3;

/// How long the line diff may search before it settles for a coarser (still valid) answer.
pub(crate) const DIFF_DEADLINE: Duration = Duration::from_secs(5);

/// How long one changed pair's word diff may search, so a page of rows stays quick.
pub(crate) const INLINE_DEADLINE: Duration = Duration::from_millis(20);

/// How much a read or a scan asks its source for at a time.
pub(crate) const READ_CHUNK: usize = 1024 * 1024;

/// Below this share of unchanged text, a changed pair is marked changed as a whole: word
/// marks over a line that's mostly new only add noise.
pub(crate) const INLINE_MIN_RATIO: f64 = 0.3;

/// The most UTF-16 units one display row holds; a longer line continues on further rows.
pub(crate) const SEGMENT_UTF16: usize = 20_000;

/// The most rows one `compare_rows` call answers; the window asks again from where it
/// stopped.
pub(crate) const ROWS_PER_CALL: u32 = 1_000;

/// Past this much row text, a `compare_rows` call stops early (after at least one row), so
/// a page of 20,000-unit rows stays a bounded answer.
pub(crate) const ROWS_TEXT_BUDGET: usize = 4 * 1024 * 1024;

/// The most bytes `compare_bytes` answers in one call.
pub(crate) const COMPARE_BYTES_MAX: usize = 64 * 1024;
