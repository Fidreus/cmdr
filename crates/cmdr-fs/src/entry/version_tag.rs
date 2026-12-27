//! [`VersionTag`]: which version of a file a server says it holds.

use std::num::NonZeroU64;

use serde::{Deserialize, Serialize};

/// Which version of a file its server holds, where the server names versions: a WebDAV or S3 ETag,
/// S3's version id, an NFS date down to the nanosecond. Two fresh stats with one tag are one
/// version; a tag says nothing about the content, and means nothing on another server.
///
/// A digest, ❌ never the server's own text: a listing holds a row per file, and a tag has to be
/// `Copy` and a few bytes for that. It's stored (`OriginalLook`'s record), ❗ so how it's made can't
/// change without every kept edit reading as a conflict.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct VersionTag(NonZeroU64);

impl VersionTag {
    /// The tag of an HTTP ETag. `None` for an empty one.
    ///
    /// ❗ Read without its weak mark: Apache calls a file's ETag weak for the second after a write
    /// and strong from then on, with nothing else changed.
    pub fn of_etag(etag: &str) -> Option<Self> {
        let etag = etag.trim();
        let opaque = etag.strip_prefix("W/").unwrap_or(etag).trim_matches('"');
        (!opaque.is_empty()).then(|| Self::of(&[opaque]))
    }

    /// The tag of a version named by several texts together, in this order.
    pub fn of(parts: &[&str]) -> Self {
        let mut hasher = blake3::Hasher::new();
        for part in parts {
            // Each with its length, so `ab` + `c` isn't `a` + `bc`.
            hasher.update(&(part.len() as u64).to_le_bytes());
            hasher.update(part.as_bytes());
        }
        let mut first = [0; 8];
        first.copy_from_slice(&hasher.finalize().as_bytes()[..8]);
        Self(NonZeroU64::new(u64::from_le_bytes(first)).unwrap_or(NonZeroU64::MIN))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_etag_is_the_same_one_weak_or_strong_and_another_one_isnt() {
        let tag = VersionTag::of_etag("\"5-abc\"");
        assert!(tag.is_some());
        assert_eq!(VersionTag::of_etag("W/\"5-abc\""), tag);
        assert_eq!(VersionTag::of_etag(" 5-abc "), tag, "some servers leave the quotes out");
        assert_ne!(VersionTag::of_etag("\"5-abd\""), tag);
        assert_eq!(VersionTag::of_etag("\"\""), None);
    }

    #[test]
    fn parts_dont_run_into_each_other() {
        assert_ne!(VersionTag::of(&["ab", "c"]), VersionTag::of(&["a", "bc"]));
    }

    /// Stored in the records of kept edits.
    #[test]
    fn how_a_tag_is_made_stays() {
        let stored = serde_json::to_string(&VersionTag::of(&["5-abc"])).expect("serializes");
        assert_eq!(stored, "12393441648509717051");
    }
}
