//! One side of a text compare: the whole file read through its held handle, decoded
//! the way the viewer decodes it, and split into lines that remember how they ended.

use crate::encoding::{DETECT_HEAD_BYTES, FileEncoding, decode_line, detect_from_head};
use crate::source::OpenedFile;

use super::{CompareError, CompareSide, LineEnding, READ_CHUNK, TEXT_COMPARE_MAX_BYTES, TEXT_COMPARE_MAX_LINES};

// A decoded byte takes at most three UTF-8 bytes (U+FFFD, a Windows-1252 `€`, half a
// UTF-16 unit), so a capped side's offsets always fit a `u32`.
const _: () = assert!(TEXT_COMPARE_MAX_BYTES * 3 < u32::MAX as u64);

/// Where one line sits in its side's text, without its line break.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct LineSpan {
    start: u32,
    end: u32,
    pub ending: LineEnding,
}

/// A side's decoded text and its lines.
pub(crate) struct TextSide {
    text: String,
    lines: Vec<LineSpan>,
    pub encoding: FileEncoding,
}

impl TextSide {
    /// Splits decoded `text` into lines. A final line break ends the last line; no empty
    /// line follows it (as in the viewer, `rows.rs`). A `\r` before a `\n` belongs to the
    /// break; a lone `\r` is text.
    pub fn from_text(text: String, encoding: FileEncoding) -> Self {
        let bytes = text.as_bytes();
        let mut lines = Vec::new();
        let mut start = 0usize;
        for newline in memchr::memchr_iter(b'\n', bytes) {
            let (end, ending) = if newline > start && bytes[newline - 1] == b'\r' {
                (newline - 1, LineEnding::CrLf)
            } else {
                (newline, LineEnding::Lf)
            };
            lines.push(LineSpan {
                start: start as u32,
                end: end as u32,
                ending,
            });
            start = newline + 1;
        }
        if start < bytes.len() {
            lines.push(LineSpan {
                start: start as u32,
                end: bytes.len() as u32,
                ending: LineEnding::None,
            });
        }
        Self { text, lines, encoding }
    }

    pub fn len(&self) -> usize {
        self.lines.len()
    }

    /// Line `index`'s text, without its line break.
    pub fn line(&self, index: usize) -> &str {
        let span = self.lines[index];
        &self.text[span.start as usize..span.end as usize]
    }

    pub fn ending(&self, index: usize) -> LineEnding {
        self.lines[index].ending
    }
}

/// Refuses a side too big for the text diff, before a byte of it is read.
pub(crate) fn check_size(side: CompareSide, size: u64) -> Result<(), CompareError> {
    if size > TEXT_COMPARE_MAX_BYTES {
        return Err(too_large(side, size, None));
    }
    Ok(())
}

fn too_large(side: CompareSide, size: u64, lines: Option<u64>) -> CompareError {
    CompareError::TooLargeForText {
        side,
        size,
        lines,
        max_bytes: TEXT_COMPARE_MAX_BYTES,
        max_lines: TEXT_COMPARE_MAX_LINES,
    }
}

/// Reads `opened` whole in [`READ_CHUNK`] pieces, telling `on_progress` the bytes read so
/// far and stopping once `cancelled` says so, then decodes and splits it. Refuses a side
/// over either cap.
pub(crate) fn read_side(
    opened: &OpenedFile,
    side: CompareSide,
    cancelled: &dyn Fn() -> bool,
    on_progress: &mut dyn FnMut(u64),
) -> Result<TextSide, CompareError> {
    check_size(side, opened.total_bytes)?;
    let bytes = read_whole(opened, side, cancelled, on_progress)?;
    let encoding = detect_from_head(&bytes[..bytes.len().min(DETECT_HEAD_BYTES)]);
    let body = bytes.strip_prefix(encoding.bom_bytes()).unwrap_or(&bytes);
    let decoded = TextSide::from_text(decode_line(body, encoding), encoding);
    if decoded.len() as u64 > TEXT_COMPARE_MAX_LINES {
        return Err(too_large(side, opened.total_bytes, Some(decoded.len() as u64)));
    }
    Ok(decoded)
}

fn read_whole(
    opened: &OpenedFile,
    side: CompareSide,
    cancelled: &dyn Fn() -> bool,
    on_progress: &mut dyn FnMut(u64),
) -> Result<Vec<u8>, CompareError> {
    let total = opened.total_bytes as usize;
    let mut bytes = vec![0u8; total];
    let mut filled = 0usize;
    while filled < total {
        if cancelled() {
            return Err(CompareError::Cancelled);
        }
        let end = (filled + READ_CHUNK).min(total);
        let read = opened
            .source
            .read_at(filled as u64, &mut bytes[filled..end])
            .map_err(|error| CompareError::Side { side, error })?;
        if read == 0 {
            break; // the file shrank under us: compare what's there
        }
        filled += read;
        on_progress(filled as u64);
    }
    bytes.truncate(filled);
    Ok(bytes)
}
