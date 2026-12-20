//! Is this archive a bomb? Judged from its directory alone, before a byte lands.
//!
//! An archive's central directory declares each entry's packed and unpacked size, so a bomb's shape
//! shows without unpacking anything. Four signs, each picked so ordinary archives sit far from it
//! (numbers measured with `zip -9` on real data, 2026-12-20):
//!
//! - **Ratio.** Source code and docs pack 1.8–3.6 to 1; a 1.9 MB application log 13 to 1; a
//!   lockfile 4 to 1. Deflate's ceiling is about 1,032 to 1 (100 MiB of zeros packs to 100 KB), so
//!   an entry past [`ENTRY_RATIO`] (500) is near-constant data, and a whole archive past
//!   [`TOTAL_RATIO`] (200) is mostly that. Both need [`FLOOR`] (64 MiB) declared: a small
//!   high-ratio file is harmless, and the real-byte stop already bounds it.
//! - **Nested archives that unpack to more archives.** Packed data doesn't pack, so a nested archive
//!   entry ordinarily sits near 1 to 1. One that shrinks past [`NESTED_RATIO`] (20) is made of
//!   repetition (the shape of `42.zip`: sixteen copies of one inner archive), and unpacking it leads
//!   to the next layer.
//! - **Overlapping entries** (`ArchiveIndex::zip_entries_overlap`): an honest zip lays entries end to
//!   end; entries that share bytes are how a few kilobytes claim gigabytes, whatever the ratio of
//!   each looks like alone.
//!
//! Counts and the total size are the layer's limits (`extract.rs`), not signs here. A person who
//! knows the archive is fine says `force`, which skips this and the limits, never the free-space stop.

use cmdr_archive::ArchiveIndex;
use cmdr_fs::archive_format::format_for_name;
use serde::Serialize;

/// A whole archive that unpacks to more than this many times its packed size looks like a bomb.
pub(super) const TOTAL_RATIO: u64 = 200;
/// One entry that unpacks to more than this many times its packed size looks like a bomb.
pub(super) const ENTRY_RATIO: u64 = 500;
/// A nested archive entry that shrinks more than this many times is made of repetition.
pub(super) const NESTED_RATIO: u64 = 20;
/// A ratio only counts once this much is declared unpacked (a small file of zeros is harmless).
pub(super) const FLOOR: u64 = 64 * 1024 * 1024;
/// A nested archive entry smaller than this is too small to judge.
const NESTED_MIN: u64 = 16 * 1024;

/// What made an archive look like a bomb.
#[derive(Serialize, Debug, Clone, Copy, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub(crate) enum Sign {
    /// The whole archive unpacks to far more than it packs.
    Ratio,
    /// One entry does.
    EntryRatio,
    /// A nested archive is made of repetition, so it unpacks to more archives.
    NestedArchive,
    /// Entries share bytes.
    Overlap,
}

/// What the directory said: the sign, and the sizes the message quotes.
#[derive(Debug, Clone, Copy)]
pub(super) struct Verdict {
    pub(super) sign: Sign,
    pub(super) unpacked: u64,
    pub(super) packed: u64,
}

/// What a walk over the entries under the place collects.
#[derive(Debug, Default)]
pub(super) struct Tally {
    unpacked: u64,
    packed: u64,
    worst: Option<Verdict>,
}

impl Tally {
    /// Count one file entry (a folder has no size).
    pub(super) fn add(&mut self, name: &str, size: u64, packed: u64, floor: u64) {
        self.unpacked = self.unpacked.saturating_add(size);
        self.packed = self.packed.saturating_add(packed);
        let sign = if size >= floor && over(size, packed, ENTRY_RATIO) {
            Some(Sign::EntryRatio)
        } else if size >= NESTED_MIN && over(size, packed, NESTED_RATIO) && format_for_name(name).is_some() {
            Some(Sign::NestedArchive)
        } else {
            None
        };
        if let Some(sign) = sign
            && self.worst.is_none()
        {
            self.worst = Some(Verdict {
                sign,
                unpacked: size,
                packed,
            });
        }
    }

    /// The verdict: the first entry that tripped, else the whole archive's ratio, else overlap.
    pub(super) fn judge(&self, index: &ArchiveIndex, floor: u64) -> Option<Verdict> {
        if index.zip_entries_overlap() {
            return Some(Verdict {
                sign: Sign::Overlap,
                unpacked: self.unpacked,
                packed: self.packed,
            });
        }
        if let Some(worst) = self.worst {
            return Some(worst);
        }
        (self.unpacked >= floor && over(self.unpacked, self.packed, TOTAL_RATIO)).then_some(Verdict {
            sign: Sign::Ratio,
            unpacked: self.unpacked,
            packed: self.packed,
        })
    }

    pub(super) fn unpacked(&self) -> u64 {
        self.unpacked
    }
}

/// Whether `size` is more than `ratio` times `packed` (a packed size of 0 counts as 1 byte).
fn over(size: u64, packed: u64, ratio: u64) -> bool {
    size > packed.max(1).saturating_mul(ratio)
}

/// `1.5 GiB`-style text for a byte count.
pub(super) fn human(bytes: u64) -> String {
    const UNITS: [&str; 5] = ["bytes", "KiB", "MiB", "GiB", "TiB"];
    let mut value = bytes as f64;
    let mut unit = 0;
    while value >= 1024.0 && unit < UNITS.len() - 1 {
        value /= 1024.0;
        unit += 1;
    }
    if unit == 0 {
        format!("{bytes} bytes") // allowed-pluralize-noun: a unit label, 1 byte is never shown alone
    } else {
        format!("{value:.1} {}", UNITS[unit])
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_signs_sit_far_from_ordinary_archives() {
        let mib = 1024 * 1024;
        let mut ordinary = Tally::default();
        // Text at 13 to 1 (the application log), a photo at 1 to 1, a lockfile at 4 to 1.
        ordinary.add("app.log", 100 * mib, 100 * mib / 13, FLOOR);
        ordinary.add("photo.jpg", 8 * mib, 8 * mib, FLOOR);
        ordinary.add("Cargo.lock", mib, mib / 4, FLOOR);
        ordinary.add("inner.zip", 5 * mib, 5 * mib, FLOOR);
        assert!(ordinary.worst.is_none());
        assert!(!(ordinary.unpacked >= FLOOR && over(ordinary.unpacked, ordinary.packed, TOTAL_RATIO)));
    }

    #[test]
    fn a_ratio_sits_exactly_at_its_edge() {
        assert!(!over(500, 1, 500));
        assert!(over(501, 1, 500));
        assert!(over(1, 0, 0), "a packed size of 0 counts as 1 byte");
        assert_eq!(human(1536), "1.5 KiB");
        assert_eq!(human(10), "10 bytes");
    }
}
