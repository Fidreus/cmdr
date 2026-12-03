//! RAR 5's variable-length integer, plus what both header parsers share: the
//! bounds-checked cursor over one header's bytes and the [`Step`] a parse
//! answers. Pure: slices in, values or a typed refusal out.
//!
//! A vint stores seven bits per byte, low bits first, with the high bit as the
//! continuation flag (technote § "vint"). RAR pads a vint it reserved space for
//! with `0x80` bytes (zero with the continuation flag), so a non-minimal
//! encoding is legal and accepted. What isn't: more than ten bytes, or a tenth
//! byte carrying anything past bit 63, since the value no longer fits a `u64`.

use super::super::error::ArchiveError;

/// What a header parser made of the bytes it was given.
pub(super) enum Step<T> {
    /// The header needs this many bytes, counted from its first byte.
    Need(usize),
    Done(T),
}

/// The longest vint that still fits a `u64`.
pub(super) const MAX_VINT_LEN: usize = 10;

/// Reads one vint from the front of `buf`: `Ok(Some((value, len)))`, or
/// `Ok(None)` when `buf` ends before the vint does (the caller fetches more).
pub(super) fn read_vint(buf: &[u8]) -> Result<Option<(u64, usize)>, ArchiveError> {
    let mut value = 0u64;
    for index in 0..MAX_VINT_LEN {
        let Some(&byte) = buf.get(index) else {
            return Ok(None);
        };
        // The tenth byte holds bit 63 alone: any other bit, or a continuation,
        // would describe a value past `u64`.
        if index == MAX_VINT_LEN - 1 && byte > 1 {
            return Err(corrupt("a vint longer than 64 bits"));
        }
        value |= u64::from(byte & 0x7f) << (7 * index);
        if byte & 0x80 == 0 {
            return Ok(Some((value, index + 1)));
        }
    }
    unreachable!("the tenth byte either ends the vint or is refused above")
}

/// A bounds-checked reader over one complete header (or one extra record).
/// Every read that would run past the end is `Corrupt`: the header's size field
/// already said how long it is, so running out means a field lied.
pub(super) struct Fields<'a> {
    buf: &'a [u8],
    pos: usize,
}

impl<'a> Fields<'a> {
    pub(super) fn new(buf: &'a [u8]) -> Self {
        Self { buf, pos: 0 }
    }

    /// Bytes not read yet.
    pub(super) fn remaining(&self) -> usize {
        self.buf.len() - self.pos
    }

    pub(super) fn vint(&mut self, what: &str) -> Result<u64, ArchiveError> {
        match read_vint(&self.buf[self.pos..])? {
            Some((value, len)) => {
                self.pos += len;
                Ok(value)
            }
            None => Err(overrun(what)),
        }
    }

    /// A vint used as a length or a count inside this buffer, so it must fit a
    /// `usize`; whether it fits the buffer is the caller's [`Self::bytes`] check.
    pub(super) fn len_vint(&mut self, what: &str) -> Result<usize, ArchiveError> {
        usize::try_from(self.vint(what)?).map_err(|_| overrun(what))
    }

    pub(super) fn bytes(&mut self, len: usize, what: &str) -> Result<&'a [u8], ArchiveError> {
        let end = self.pos.checked_add(len).filter(|end| *end <= self.buf.len());
        let Some(end) = end else {
            return Err(overrun(what));
        };
        let out = &self.buf[self.pos..end];
        self.pos = end;
        Ok(out)
    }

    pub(super) fn array<const N: usize>(&mut self, what: &str) -> Result<[u8; N], ArchiveError> {
        // Converting the slice (never a zeroed buffer filled in place) keeps a
        // salt or IV read here from looking like a hard-coded value to CodeQL.
        self.bytes(N, what)?.try_into().map_err(|_| overrun(what))
    }

    pub(super) fn u8(&mut self, what: &str) -> Result<u8, ArchiveError> {
        Ok(self.array::<1>(what)?[0])
    }

    pub(super) fn u16(&mut self, what: &str) -> Result<u16, ArchiveError> {
        Ok(u16::from_le_bytes(self.array(what)?))
    }

    pub(super) fn u32(&mut self, what: &str) -> Result<u32, ArchiveError> {
        Ok(u32::from_le_bytes(self.array(what)?))
    }

    pub(super) fn u64(&mut self, what: &str) -> Result<u64, ArchiveError> {
        Ok(u64::from_le_bytes(self.array(what)?))
    }

    /// Splits the buffer at `at` bytes from its start: `self` keeps the bytes
    /// before it, the returned cursor the bytes from it on. The header's extra
    /// area is its last `extra_size` bytes, so this is how the fixed fields and
    /// the extra area part ways. `at` before the bytes already read means the
    /// extra area overlaps fields that were read: `Corrupt`.
    pub(super) fn split_off(&mut self, at: usize, what: &str) -> Result<Fields<'a>, ArchiveError> {
        if at < self.pos || at > self.buf.len() {
            return Err(overrun(what));
        }
        let tail = Fields::new(&self.buf[at..]);
        self.buf = &self.buf[..at];
        Ok(tail)
    }
}

fn overrun(what: &str) -> ArchiveError {
    corrupt(&format!("the {what} runs past the end of its header")) // allowed-pluralize-noun: `what` is a field name, not a count
}

pub(super) fn corrupt(what: &str) -> ArchiveError {
    ArchiveError::Corrupt(format!("RAR: {what}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_minimal_and_padded_vints() {
        assert_eq!(read_vint(&[0x05]).unwrap(), Some((5, 1)));
        assert_eq!(read_vint(&[0x80, 0x01]).unwrap(), Some((128, 2)));
        // RAR's preallocated padding: zeros with the continuation flag.
        assert_eq!(read_vint(&[0x85, 0x80, 0x80, 0x00]).unwrap(), Some((5, 4)));
        assert_eq!(
            read_vint(&[0xff; 9].iter().copied().chain([0x01]).collect::<Vec<_>>()).unwrap(),
            Some((u64::MAX, 10))
        );
    }

    #[test]
    fn an_unfinished_vint_asks_for_more() {
        assert_eq!(read_vint(&[]).unwrap(), None);
        assert_eq!(read_vint(&[0x80, 0x80]).unwrap(), None);
    }

    #[test]
    fn an_eleventh_byte_or_bits_past_63_are_refused() {
        let eleven: Vec<u8> = [0x80; 10].iter().copied().chain([0x00]).collect();
        assert!(matches!(read_vint(&eleven), Err(ArchiveError::Corrupt(_))));
        let too_wide: Vec<u8> = [0x80; 9].iter().copied().chain([0x02]).collect();
        assert!(matches!(read_vint(&too_wide), Err(ArchiveError::Corrupt(_))));
    }

    #[test]
    fn the_cursor_refuses_to_read_past_its_buffer() {
        let mut fields = Fields::new(&[0x03, b'a', b'b']);
        let len = fields.len_vint("name length").unwrap();
        assert!(matches!(fields.bytes(len, "name"), Err(ArchiveError::Corrupt(_))));
        let mut fields = Fields::new(&[1, 2, 3]);
        assert!(matches!(fields.u32("mtime"), Err(ArchiveError::Corrupt(_))));
        let mut fields = Fields::new(&[1, 2, 3, 4]);
        fields.u8("one").unwrap();
        assert!(matches!(
            fields.split_off(0, "extra area"),
            Err(ArchiveError::Corrupt(_))
        ));
    }
}
