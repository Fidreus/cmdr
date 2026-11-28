//! The diff engine: the one file that names `similar`. Everything above it speaks our
//! own [`Op`], so swapping the engine touches nothing else.
//!
//! Lines are diffed by key, and the key is ours: a line's text (spaces and tabs dropped
//! under "ignore whitespace") plus how it ended (CRLF and LF one ending under "ignore line
//! endings"; a missing final break always its own).
//! Keys are interned to `u32`s first, so the engine hashes small integers rather than
//! whole lines.

use std::borrow::Cow;
use std::collections::HashMap;
use std::hash::Hash;
use std::time::Duration;

use cmdr_fs::rt;
use similar::{Algorithm, DiffOp, capture_diff_slices_deadline};

use super::text::TextSide;
use super::{DIFF_DEADLINE, LineEnding};

/// One stretch of a diff, by index into each side's sequence.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Op {
    Equal {
        left: usize,
        right: usize,
        len: usize,
    },
    /// Only on the left.
    Removed {
        left: usize,
        len: usize,
    },
    /// Only on the right.
    Added {
        right: usize,
        len: usize,
    },
    /// A run of left items that became a run of right items.
    Replaced {
        left: usize,
        left_len: usize,
        right: usize,
        right_len: usize,
    },
}

/// What two lines may differ in and still count as equal.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) struct LineKeyOptions {
    pub ignore_whitespace: bool,
    pub ignore_line_endings: bool,
}

/// Diffs two sides line by line (patience, which keeps unique lines such as function
/// headers anchored), under [`DIFF_DEADLINE`]: past it the engine settles for a coarser
/// diff that is still a valid edit script.
pub(crate) fn diff_lines(left: &TextSide, right: &TextSide, options: LineKeyOptions) -> Vec<Op> {
    diff_lines_within(left, right, options, DIFF_DEADLINE)
}

pub(crate) fn diff_lines_within(
    left: &TextSide,
    right: &TextSide,
    options: LineKeyOptions,
    deadline: Duration,
) -> Vec<Op> {
    let mut interner = HashMap::new();
    let left_keys = intern_side(left, options, &mut interner);
    let right_keys = intern_side(right, options, &mut interner);
    diff_slices(&left_keys, &right_keys, Algorithm::Patience, deadline)
}

/// Diffs two token sequences (the inline word diff) under `deadline`.
pub(crate) fn diff_tokens<T: Hash + Eq>(left: &[T], right: &[T], deadline: Duration) -> Vec<Op> {
    diff_slices(left, right, Algorithm::Myers, deadline)
}

fn diff_slices<T: Hash + Eq>(left: &[T], right: &[T], algorithm: Algorithm, deadline: Duration) -> Vec<Op> {
    capture_diff_slices_deadline(algorithm, left, right, Some(rt::now() + deadline))
        .into_iter()
        .map(op_of)
        .collect()
}

fn op_of(op: DiffOp) -> Op {
    match op {
        DiffOp::Equal {
            old_index,
            new_index,
            len,
        } => Op::Equal {
            left: old_index,
            right: new_index,
            len,
        },
        DiffOp::Delete { old_index, old_len, .. } => Op::Removed {
            left: old_index,
            len: old_len,
        },
        DiffOp::Insert { new_index, new_len, .. } => Op::Added {
            right: new_index,
            len: new_len,
        },
        DiffOp::Replace {
            old_index,
            old_len,
            new_index,
            new_len,
        } => Op::Replaced {
            left: old_index,
            left_len: old_len,
            right: new_index,
            right_len: new_len,
        },
    }
}

type Interner<'a> = HashMap<(Cow<'a, str>, u8), u32>;

fn intern_side<'a>(side: &'a TextSide, options: LineKeyOptions, interner: &mut Interner<'a>) -> Vec<u32> {
    (0..side.len())
        .map(|index| {
            let key = line_key(side.line(index), side.ending(index), options);
            let next = interner.len() as u32;
            *interner.entry(key).or_insert(next)
        })
        .collect()
}

fn line_key(text: &str, ending: LineEnding, options: LineKeyOptions) -> (Cow<'_, str>, u8) {
    let text = if options.ignore_whitespace && text.contains([' ', '\t']) {
        Cow::Owned(text.chars().filter(|c| !matches!(c, ' ' | '\t')).collect())
    } else {
        Cow::Borrowed(text)
    };
    // A missing final line break stays a difference either way: the option is about CRLF
    // against LF, and a file that ends mid-line really does differ.
    let ending = match (ending, options.ignore_line_endings) {
        (LineEnding::Lf, _) | (LineEnding::CrLf, true) => 1,
        (LineEnding::CrLf, false) => 2,
        (LineEnding::None, _) => 3,
    };
    (text, ending)
}
