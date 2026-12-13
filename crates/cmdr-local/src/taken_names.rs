//! The names a destination folder already holds, read ONCE, so the conflict scan stats only
//! the source names that might collide instead of one stat per source (a 200,000-file paste
//! into an empty folder paid 200,000 stats to learn nothing). Both local siblings' scans
//! filter through it.
//!
//! The key is `name_fold::collision_candidate_key`, looser than any filesystem's own rule, and
//! every hit is still confirmed by the scan's stat. So the answer is exactly the per-name
//! probe's on every volume: a case-sensitive APFS still keeps `Foo` and `foo` apart (the stat
//! of `Foo` misses), and a case-insensitive one still finds `README` taken by `readme`.

use std::collections::HashSet;
use std::io::ErrorKind;
use std::path::Path;

use cmdr_fs::app_path::AppNameBuf;
use cmdr_fs::name_fold::collision_candidate_key;

/// What a destination folder's one read said.
pub(crate) enum TakenNames {
    /// The folder isn't there (or isn't a folder): nothing can collide, as the per-name
    /// stat would have found.
    Nothing,
    /// The candidate keys of every name the folder holds.
    Keys(HashSet<String>),
    /// The folder couldn't be listed (search-only permission, a listing that stopped
    /// midway): every name is probed, as before.
    Unknown,
}

impl TakenNames {
    /// Reads `dir` once.
    pub(crate) fn read(dir: &Path) -> Self {
        let entries = match cmdr_fs::dir_read::read_dir(dir) {
            Ok(entries) => entries,
            Err(e) if matches!(e.kind(), ErrorKind::NotFound | ErrorKind::NotADirectory) => return Self::Nothing,
            Err(_) => return Self::Unknown,
        };
        let mut keys = HashSet::new();
        for entry in entries {
            let Ok(entry) = entry else {
                return Self::Unknown;
            };
            // The listed name in app spelling, the alphabet the source names arrive in.
            let Ok(name) = AppNameBuf::from_native_os(entry.file_name_ref()) else {
                return Self::Unknown;
            };
            keys.insert(collision_candidate_key(&name.wire()).into_owned());
        }
        Self::Keys(keys)
    }

    /// Whether `name` (a source's app spelling) may already be taken, so it's worth a stat.
    pub(crate) fn may_hold(&self, name: &str) -> bool {
        match self {
            Self::Nothing => false,
            Self::Unknown => true,
            // A name with a `~` may be a FAT or NTFS short name (`LONGFI~1.TXT`), which a
            // lookup resolves but no listing shows: always asked.
            Self::Keys(keys) => name.contains('~') || keys.contains(collision_candidate_key(name).as_ref()),
        }
    }
}
