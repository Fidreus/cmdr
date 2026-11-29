//! Multi-volume sets: what the later parts are called, and reading an entry's
//! data across them.
//!
//! **Names come from the first part's own file name, ❌ never from inside the
//! archive** (RAR 5's metadata record carries an "original archive name"; it's
//! ignored). They're generated, ❌ never found by listing the folder: a remote
//! listing is expensive, and a folder listing can't be trusted to be complete.
//!
//! - **Numbered** (every RAR 5 set, and RAR 4 with main flag 0x10): the LAST run
//!   of digits before the extension is the part number, so `movie.2019.part01.rar`
//!   is followed by `movie.2019.part02.rar`. The digit width is kept, widening
//!   only once the number outgrows it (`part9` → `part10`), and so is the case.
//! - **Old style** (RAR 4 without flag 0x10): `name.rar`, then `name.r00` …
//!   `name.r99`, `name.s00` …, up to `name.z99`; the extension's case is kept.

use std::cell::RefCell;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use super::super::error::ArchiveError;
use super::super::source::ArchiveByteSource;

/// The most parts a set may have: a walk that reaches this many and is told
/// there's another refuses `TooLarge`. Each part costs a header walk (a
/// `get_metadata` and ranged reads on a remote parent) and, header-encrypted, a
/// key derivation of its own, so this also bounds those.
pub(super) const MAX_VOLUMES: usize = 10_000;

/// How a set names its later parts.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Naming {
    /// `name.partN.rar`.
    Numbered,
    /// `name.rar`, `name.r00`, `name.r01`, ….
    OldStyle,
}

/// The names of a set's parts, generated from the first part's file name.
#[derive(Debug, Clone)]
pub(super) struct VolumeNames {
    first: String,
    naming: Naming,
}

impl VolumeNames {
    pub(super) fn new(first: &str, naming: Naming) -> Self {
        Self {
            first: first.to_string(),
            naming,
        }
    }

    /// The file name of the part at `index` (0 is the first part itself).
    /// `Unsupported` when the first part's name can't number its parts: no
    /// digits to count up in a numbered set, an old-style set past `.z99`, or no
    /// name at all (a parse that wasn't told one).
    pub(super) fn name(&self, index: usize) -> Result<String, ArchiveError> {
        if index == 0 {
            return Ok(self.first.clone());
        }
        let unnamed =
            || ArchiveError::Unsupported("a RAR volume set whose first part's name can't number its parts".to_string());
        if self.first.is_empty() {
            return Err(unnamed());
        }
        // The extension is everything from the last dot; a name without one is
        // all stem.
        let (stem, extension) = match self.first.rfind('.') {
            Some(dot) if dot > 0 => self.first.split_at(dot),
            _ => (self.first.as_str(), ""),
        };
        match self.naming {
            Naming::Numbered => {
                let digits_end = stem
                    .char_indices()
                    .rev()
                    .find(|(_, c)| c.is_ascii_digit())
                    .map(|(at, _)| at + 1)
                    .ok_or_else(unnamed)?;
                let digits_start = stem[..digits_end]
                    .char_indices()
                    .rev()
                    .take_while(|(_, c)| c.is_ascii_digit())
                    .last()
                    .map_or(digits_end, |(at, _)| at);
                let digits = &stem[digits_start..digits_end];
                let first_number: u64 = digits.parse().map_err(|_| unnamed())?;
                let number = first_number.checked_add(index as u64).ok_or_else(unnamed)?;
                Ok(format!(
                    "{}{number:0width$}{}{extension}",
                    &stem[..digits_start],
                    &stem[digits_end..],
                    width = digits.len()
                ))
            }
            Naming::OldStyle => {
                let upper = extension.chars().nth(1).is_some_and(|c| c.is_ascii_uppercase());
                let k = index - 1;
                let letter = u8::try_from(k / 100)
                    .ok()
                    .and_then(|step| b'r'.checked_add(step))
                    .filter(|letter| *letter <= b'z')
                    .ok_or_else(unnamed)?;
                let letter = if upper { letter.to_ascii_uppercase() } else { letter } as char;
                Ok(format!("{stem}.{letter}{:02}", k % 100))
            }
        }
    }
}

/// The set's parts as one read sees them: the first part's source, which
/// opens the rest by name ([`ArchiveByteSource::sibling`]), lazily and one at
/// a time (a read moves forward through the parts, so holding every part it
/// touched would pin one open file per part for nothing).
pub(super) struct Parts<'a> {
    first: &'a dyn ArchiveByteSource,
    names: &'a [String],
    current: RefCell<Option<(usize, Arc<dyn ArchiveByteSource>)>>,
    /// Where a read of unknown length counts the stored bytes it has read, for
    /// its `stored_progress` (`reader::StoredTap`).
    tap: Option<Arc<AtomicU64>>,
}

impl<'a> Parts<'a> {
    /// `names` is every part's file name, the first part's included.
    pub(super) fn new(first: &'a dyn ArchiveByteSource, names: &'a [String]) -> Self {
        Self {
            first,
            names,
            current: RefCell::new(None),
            tap: None,
        }
    }

    /// These parts, counting every stored byte read into `read`.
    pub(super) fn tapped(mut self, read: Arc<AtomicU64>) -> Self {
        self.tap = Some(read);
        self
    }

    /// Reads from the part at `volume`, like [`ArchiveByteSource::read_at`].
    /// `MissingVolume` when that part isn't there any more.
    pub(super) fn read_at(&self, volume: usize, offset: u64, buf: &mut [u8]) -> Result<usize, ArchiveError> {
        let n = self.read_part(volume, offset, buf)?;
        if let Some(tap) = &self.tap {
            tap.fetch_add(n as u64, Ordering::Relaxed);
        }
        Ok(n)
    }

    fn read_part(&self, volume: usize, offset: u64, buf: &mut [u8]) -> Result<usize, ArchiveError> {
        if volume == 0 {
            return Ok(self.first.read_at(offset, buf)?);
        }
        let mut current = self.current.borrow_mut();
        let open = match current.take() {
            Some((at, source)) if at == volume => source,
            _ => {
                let name = self
                    .names
                    .get(volume)
                    .ok_or_else(|| super::vint::corrupt("a data segment in a part the set doesn't have"))?;
                self.first
                    .sibling(name)?
                    .ok_or_else(|| ArchiveError::MissingVolume(name.clone()))?
            }
        };
        let read = open.read_at(offset, buf);
        *current = Some((volume, open));
        Ok(read?)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn names(first: &str, naming: Naming, count: usize) -> Vec<String> {
        let names = VolumeNames::new(first, naming);
        (0..count).map(|at| names.name(at).expect("a name")).collect()
    }

    #[test]
    fn numbered_parts_keep_the_width_and_widen_past_it() {
        assert_eq!(
            names("movie.part1.rar", Naming::Numbered, 3),
            ["movie.part1.rar", "movie.part2.rar", "movie.part3.rar"]
        );
        assert_eq!(names("movie.part01.rar", Naming::Numbered, 2)[1], "movie.part02.rar");
        assert_eq!(names("set.part0001.rar", Naming::Numbered, 2)[1], "set.part0002.rar");
        assert_eq!(names("movie.part9.rar", Naming::Numbered, 2)[1], "movie.part10.rar");
        assert_eq!(names("m.part99.rar", Naming::Numbered, 2)[1], "m.part100.rar");
    }

    #[test]
    fn numbered_parts_count_the_last_digits_and_keep_the_case() {
        assert_eq!(
            names("trip.2019.part1.rar", Naming::Numbered, 2)[1],
            "trip.2019.part2.rar"
        );
        assert_eq!(names("BACKUP.PART1.RAR", Naming::Numbered, 2)[1], "BACKUP.PART2.RAR");
        assert_eq!(names("x.part1.cbr", Naming::Numbered, 2)[1], "x.part2.cbr");
    }

    #[test]
    fn old_style_parts_roll_from_r99_to_s00() {
        let names = VolumeNames::new("backup.rar", Naming::OldStyle);
        assert_eq!(names.name(1).expect("name"), "backup.r00");
        assert_eq!(names.name(100).expect("name"), "backup.r99");
        assert_eq!(names.name(101).expect("name"), "backup.s00");
        assert_eq!(names.name(900).expect("name"), "backup.z99");
        assert!(matches!(names.name(901), Err(ArchiveError::Unsupported(_))));
        assert_eq!(
            VolumeNames::new("BACKUP.RAR", Naming::OldStyle).name(1).expect("name"),
            "BACKUP.R00"
        );
    }

    #[test]
    fn a_name_that_cant_number_its_parts_refuses_typed() {
        for first in ["backup.rar", ""] {
            let err = VolumeNames::new(first, Naming::Numbered).name(1);
            assert!(matches!(err, Err(ArchiveError::Unsupported(_))), "{first}: {err:?}");
        }
        assert!(VolumeNames::new("", Naming::OldStyle).name(1).is_err());
    }
}
