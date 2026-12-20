//! How a tag read asks the server, chosen by how many of this share's files carry a tag.
//!
//! smb2 reads one xattr two ways. `Verified` lists the file's streams first: one cheap round trip
//! answers an untagged file, and a tagged one costs a second. `AssumePathsExist` opens the stream by
//! name and reads: one round trip for every file, but a missing stream is a failed open, which a
//! Samba (a QNAP at least) serves slower than a stream listing. So the cheaper way depends on the
//! share of tagged files. QNAP, LAN, four sessions, 5,000 files (2026-12-20,
//! `docs/notes/smb-finder-tags-2026-12-20.md`): at 5% tagged `Verified` read about 3,500 files/s and
//! `Assume` about 2,500; at 50%, 1,900 against 2,700; at 100%, 1,200 against 2,800.
//!
//! The app asks for `Assume`'s MEANING (a row gone since the listing reads as no tags). This module
//! picks the wire from the share's running tag density and the caller turns a `Verified` "file not
//! found" into that same answer, so the semantics don't depend on the wire.

use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};

/// At or above this share of tagged files (permille), `Assume` is the cheaper read. The two cost lines
/// cross near 20% on the QNAP; a share nobody measured starts sparse, as tags are in practice.
const ASSUME_FROM_PERMILLE: u32 = 200;

/// A share's running tag density, in permille, as an exponential average over its reads, and
/// whether the share refused the listing wire outright.
#[derive(Debug, Default)]
pub(super) struct TagDensity {
    permille: AtomicU32,
    /// A whole batch failed on the listing wire with a refusal (`note_listing_batch`): this server
    /// can't list a file's streams, so it opens by name from now on, whatever the density says.
    listing_refused: AtomicBool,
}

impl TagDensity {
    /// Whether the next read should list streams first (`Verified`'s wire).
    pub(super) fn prefers_listing(&self) -> bool {
        !self.listing_refused.load(Ordering::Relaxed) && self.permille.load(Ordering::Relaxed) < ASSUME_FROM_PERMILLE
    }

    /// Looks at a batch read on the listing wire, one entry per file: `None` answered, `Some(kind)`
    /// failed. When EVERY file failed with a refusal (unsupported, malformed, or an unclassified
    /// status), the server can't serve that wire: the share switches to opening by name for good, and
    /// this answers `true` so the caller re-reads the batch that way. A gone file, a dropped
    /// connection, a timeout, or any file answering says nothing about the wire. A false switch costs
    /// only speed in a sparse folder; staying would read no tags on that server at all.
    pub(super) fn note_listing_batch(&self, failures: impl IntoIterator<Item = Option<smb2::ErrorKind>>) -> bool {
        use smb2::ErrorKind::{InvalidData, Other, Unsupported};
        let mut any = false;
        for failure in failures {
            any = true;
            if !matches!(failure, Some(Unsupported | InvalidData | Other)) {
                return false;
            }
        }
        if any {
            self.listing_refused.store(true, Ordering::Relaxed);
        }
        any
    }

    /// Folds in a read of `answered` files, `tagged` of which had the attribute. Half weight per read,
    /// so a few reads settle it; a read with no answers says nothing.
    pub(super) fn observe(&self, tagged: usize, answered: usize) {
        if answered == 0 {
            return;
        }
        let seen = (tagged * 1000 / answered) as u32;
        let _ = self
            .permille
            .try_update(Ordering::Relaxed, Ordering::Relaxed, |old| Some((old + seen) / 2));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_fresh_share_lists_streams_first() {
        assert!(TagDensity::default().prefers_listing());
    }

    #[test]
    fn a_mostly_tagged_share_switches_to_opening_by_name() {
        let density = TagDensity::default();
        density.observe(500, 500);
        assert!(!density.prefers_listing(), "after one full read");
        density.observe(0, 500);
        density.observe(0, 500);
        assert!(density.prefers_listing(), "and back after sparse reads");
    }

    #[test]
    fn five_percent_stays_on_listing_and_half_switches() {
        let sparse = TagDensity::default();
        for _ in 0..8 {
            sparse.observe(25, 500);
        }
        assert!(sparse.prefers_listing());
        let half = TagDensity::default();
        for _ in 0..8 {
            half.observe(250, 500);
        }
        assert!(!half.prefers_listing());
    }

    #[test]
    fn a_read_with_no_answers_changes_nothing() {
        let density = TagDensity::default();
        density.observe(500, 500);
        density.observe(0, 0);
        assert!(!density.prefers_listing());
    }

    use smb2::ErrorKind::{ConnectionLost, NotFound, Other, TimedOut, Unsupported};

    /// A server that can't list a file's streams fails every file of a batch on that wire; it
    /// switches to opening by name for good, whatever the density says later.
    #[test]
    fn a_batch_the_listing_wire_refused_switches_the_share_to_opening_by_name() {
        let density = TagDensity::default();
        assert!(density.note_listing_batch([Some(Unsupported), Some(Other), Some(Unsupported)]));
        assert!(!density.prefers_listing());
        density.observe(0, 500);
        density.observe(0, 500);
        assert!(!density.prefers_listing(), "sticky: a sparse share can't switch back");
    }

    /// Only a refusal on EVERY file counts. A dropped connection, a timeout, a gone file, or one
    /// file answering says nothing about the wire.
    #[test]
    fn a_partial_or_transient_failure_keeps_the_listing_wire() {
        for batch in [
            vec![Some(Unsupported), None],
            vec![Some(ConnectionLost), Some(ConnectionLost)],
            vec![Some(TimedOut)],
            vec![Some(NotFound), Some(Unsupported)],
            vec![],
        ] {
            let density = TagDensity::default();
            assert!(!density.note_listing_batch(batch.clone()), "{batch:?}");
            assert!(density.prefers_listing(), "{batch:?}");
        }
    }
}
