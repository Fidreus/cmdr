//! Byte offsets (what the TOML parser's spans carry) to 1-based line and character
//! column (what a person counts in their editor).

use crate::problem::TextPosition;

pub(crate) struct LineIndex<'a> {
    source: &'a str,
    /// Byte offset where each line starts; the first is 0.
    line_starts: Vec<usize>,
}

impl<'a> LineIndex<'a> {
    pub(crate) fn new(source: &'a str) -> Self {
        let line_starts = std::iter::once(0)
            .chain(source.match_indices('\n').map(|(i, _)| i + 1))
            .collect();
        Self { source, line_starts }
    }

    /// The position of a byte offset. An offset past the end, or inside a multibyte
    /// character (a recovered span can be ragged), clamps back to the nearest character
    /// start rather than panicking.
    pub(crate) fn position(&self, offset: usize) -> TextPosition {
        let mut offset = offset.min(self.source.len());
        while !self.source.is_char_boundary(offset) {
            offset -= 1;
        }
        let line = self.line_starts.partition_point(|&start| start <= offset);
        let line_start = self.line_starts[line - 1];
        let column = self.source[line_start..offset].chars().count() + 1;
        TextPosition {
            line: saturating_u32(line),
            column: saturating_u32(column),
        }
    }
}

fn saturating_u32(n: usize) -> u32 {
    u32::try_from(n).unwrap_or(u32::MAX)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(source: &str, offset: usize) -> (u32, u32) {
        let p = LineIndex::new(source).position(offset);
        (p.line, p.column)
    }

    #[test]
    fn lines_and_columns_are_one_based() {
        assert_eq!(at("abc", 0), (1, 1));
        assert_eq!(at("abc\ndef", 4), (2, 1));
        assert_eq!(at("abc\ndef", 6), (2, 3));
        assert_eq!(at("abc\r\ndef", 5), (2, 1));
    }

    #[test]
    fn columns_count_characters_not_bytes() {
        // "🎨" is four bytes, "é" two: the `x` is the third character either way.
        assert_eq!(at("🎨 x", 5), (1, 3));
        assert_eq!(at("é x", 3), (1, 3));
    }

    #[test]
    fn ragged_offsets_clamp_instead_of_panicking() {
        assert_eq!(at("🎨", 2), (1, 1));
        assert_eq!(at("ab", 99), (1, 3));
        assert_eq!(at("", 0), (1, 1));
    }
}
