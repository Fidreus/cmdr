//! The line diff's pipeline: key the lines and diff them (`diff.rs`), then slide each
//! ambiguous block to its natural place (`slider.rs`). Its own module so neither of those
//! two depends on the other's direction: `slider.rs` speaks `diff.rs`'s vocabulary, and
//! only this file calls both.

use std::time::Duration;

use super::DIFF_DEADLINE;
#[cfg(test)]
use super::diff::Op;
use super::diff::{LineDiff, LineKeyOptions, Stopped, diff_ids, line_ids};
use super::slider::slide_until;
use super::text::TextSide;

/// Diffs two sides line by line (patience, which keeps unique lines such as function
/// headers anchored), under [`DIFF_DEADLINE`]: past it the engine settles for a coarser
/// diff that is still a valid edit script, and says so ([`LineDiff::coarse`]). Each
/// ambiguous insert or delete then slides to its natural boundary (`slider.rs`).
///
/// `stop` is polled as the work goes (per emitted Myers op, between gaps, per slid block),
/// so a closed window frees its CPU and memory within moments, not after the deadline.
pub(crate) fn diff_lines_until(
    left: &TextSide,
    right: &TextSide,
    options: LineKeyOptions,
    stop: &dyn Fn() -> bool,
) -> Result<LineDiff, Stopped> {
    diff_lines_within(left, right, options, DIFF_DEADLINE, stop)
}

/// [`diff_lines_until`] with no stop flag, for tests.
#[cfg(test)]
pub(crate) fn diff_lines(left: &TextSide, right: &TextSide, options: LineKeyOptions) -> Vec<Op> {
    diff_lines_until(left, right, options, &|| false)
        .expect("nothing stops it")
        .ops
}

/// [`diff_lines_until`] under any `deadline`, for tests that trip it.
pub(crate) fn diff_lines_within(
    left: &TextSide,
    right: &TextSide,
    options: LineKeyOptions,
    deadline: Duration,
    stop: &dyn Fn() -> bool,
) -> Result<LineDiff, Stopped> {
    let ids = line_ids(left, right, options);
    if stop() {
        return Err(Stopped);
    }
    let LineDiff { ops, coarse } = diff_ids(&ids, deadline, stop)?;
    drop(ids);
    let ops = slide_until(ops, left, right, options, stop)?;
    Ok(LineDiff { ops, coarse })
}
