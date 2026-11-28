//! The changed words of one changed pair, as UTF-16 ranges into each line.
//!
//! Computed when rows are served, never at layout: a page of rows diffs at most a page
//! of pairs, each under [`INLINE_DEADLINE`].
//!
//! Tokens are our own: a run of letters and digits is one word, a run of whitespace is
//! one token, and every other character stands alone. Han, kana, and the other scripts
//! written without spaces count one character per token, so a changed character in a
//! Chinese sentence marks that character, not the sentence.
//!
//! **Decision**: a pair whose texts share less than [`INLINE_MIN_RATIO`] of their units
//! is marked as ONE range over each whole line (none for an empty line). **Why**: word
//! marks scattered over a line that's mostly new are noise, and an explicit whole-line
//! range keeps "no marks" meaning what it says: the texts are equal (a pair that
//! differs only in its line ending).

use super::diff::{Op, diff_tokens};
use super::{INLINE_DEADLINE, INLINE_MIN_RATIO, InlineRange};

/// Both cells' marks for one changed pair.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct InlineMarks {
    pub left: Vec<InlineRange>,
    pub right: Vec<InlineRange>,
}

/// One token of a line: its text and where it starts, in UTF-16 units.
#[derive(Debug, Clone, Copy)]
struct Token<'a> {
    text: &'a str,
    start: u32,
    units: u32,
}

impl Token<'_> {
    fn is_whitespace(&self) -> bool {
        self.text.chars().all(char::is_whitespace)
    }
}

/// Marks what changed between `left` and `right`. `ignore_whitespace` leaves changed
/// whitespace unmarked, as the line diff ignored it.
pub(crate) fn inline_marks(left: &str, right: &str, ignore_whitespace: bool) -> InlineMarks {
    let left_tokens = tokens(left);
    let right_tokens = tokens(right);
    let left_texts: Vec<&str> = left_tokens.iter().map(|t| t.text).collect();
    let right_texts: Vec<&str> = right_tokens.iter().map(|t| t.text).collect();
    let ops = diff_tokens(&left_texts, &right_texts, INLINE_DEADLINE);

    let left_units = units_of(&left_tokens);
    let right_units = units_of(&right_tokens);
    let equal_units: u32 = ops
        .iter()
        .filter_map(|op| match *op {
            Op::Equal { left, len, .. } => Some(units_of(&left_tokens[left..left + len])),
            _ => None,
        })
        .sum();
    let total = left_units + right_units;
    let ratio = if total == 0 {
        1.0
    } else {
        2.0 * f64::from(equal_units) / f64::from(total)
    };
    if ratio < INLINE_MIN_RATIO {
        return InlineMarks {
            left: whole(left_units),
            right: whole(right_units),
        };
    }

    let mut marks = Marker::default();
    for op in ops {
        match op {
            Op::Equal { .. } => {}
            Op::Removed { left, len } => marks.left(&left_tokens[left..left + len], ignore_whitespace),
            Op::Added { right, len } => marks.right(&right_tokens[right..right + len], ignore_whitespace),
            Op::Replaced {
                left,
                left_len,
                right,
                right_len,
            } => {
                marks.left(&left_tokens[left..left + left_len], ignore_whitespace);
                marks.right(&right_tokens[right..right + right_len], ignore_whitespace);
            }
        }
    }
    marks.0
}

fn units_of(tokens: &[Token<'_>]) -> u32 {
    tokens.iter().map(|t| t.units).sum()
}

fn whole(units: u32) -> Vec<InlineRange> {
    if units == 0 {
        return Vec::new();
    }
    vec![InlineRange { start: 0, len: units }]
}

/// Collects marked tokens into ranges, merging touching ones.
#[derive(Default)]
struct Marker(InlineMarks);

impl Marker {
    fn left(&mut self, tokens: &[Token<'_>], ignore_whitespace: bool) {
        mark(&mut self.0.left, tokens, ignore_whitespace);
    }

    fn right(&mut self, tokens: &[Token<'_>], ignore_whitespace: bool) {
        mark(&mut self.0.right, tokens, ignore_whitespace);
    }
}

fn mark(ranges: &mut Vec<InlineRange>, tokens: &[Token<'_>], ignore_whitespace: bool) {
    for token in tokens {
        if ignore_whitespace && token.is_whitespace() {
            continue;
        }
        match ranges.last_mut() {
            Some(last) if last.start + last.len == token.start => last.len += token.units,
            _ => ranges.push(InlineRange {
                start: token.start,
                len: token.units,
            }),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Class {
    Word,
    Space,
    Single,
}

fn class_of(ch: char) -> Class {
    if ch.is_whitespace() {
        Class::Space
    } else if (ch.is_alphanumeric() || ch == '_') && !written_without_spaces(ch) {
        Class::Word
    } else {
        Class::Single
    }
}

/// Han, kana, and the other CJK blocks, plus the supplementary ideograph planes.
fn written_without_spaces(ch: char) -> bool {
    matches!(ch, '\u{2E80}'..='\u{9FFF}' | '\u{F900}'..='\u{FAFF}' | '\u{20000}'..='\u{3FFFF}')
}

fn tokens(text: &str) -> Vec<Token<'_>> {
    let mut out: Vec<Token<'_>> = Vec::new();
    let mut previous: Option<Class> = None;
    let mut byte_start = 0usize;
    let mut unit = 0u32;
    for (byte, ch) in text.char_indices() {
        let class = class_of(ch);
        let joins = class != Class::Single && previous == Some(class);
        if !joins && byte > 0 {
            push_token(&mut out, text, byte_start, byte, unit);
            byte_start = byte;
        }
        previous = Some(class);
        unit += ch.len_utf16() as u32;
    }
    if !text.is_empty() {
        push_token(&mut out, text, byte_start, text.len(), unit);
    }
    out
}

/// Pushes `text[from..to]`, which ends at UTF-16 unit `end_unit`.
fn push_token<'a>(out: &mut Vec<Token<'a>>, text: &'a str, from: usize, to: usize, end_unit: u32) {
    let piece = &text[from..to];
    let units = piece.encode_utf16().count() as u32;
    out.push(Token {
        text: piece,
        start: end_unit - units,
        units,
    });
}
