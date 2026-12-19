//! The parent-aware half of the boundary confirm: the same "is this component a
//! real archive?" question as [`confirm_archive_boundary_at`](crate::confirm_archive_boundary_at),
//! asked of whatever volume holds the archive.
//!
//! The local confirm is `std::fs`-only, so it answers for a LOCAL
//! parent alone. A remote parent (direct SMB, MTP, a restic snapshot) holds a
//! `.zip` the local filesystem can't reach, so it confirms through its own
//! `get_metadata` and `read_range`, sniffed with the SAME magic predicate
//! ([`bytes_match_archive_magic`]), so local and remote agree on what "is a
//! `<format>`" means. One detector, never forked.

use cmdr_fs::app_path::{AppPath, AppPathBuf, RelativeAppPathBuf};
use cmdr_fs::archive_format::{NameVerdict, archive_boundary_candidate_at};
use cmdr_fs::volume::Volume;

use super::boundary::{ARCHIVE_MAGIC_PREFIX_LEN, bytes_match_archive_magic, confirmed_format_on_disk, verdict_at};
use super::read::ArchiveFormat;

/// The boundary confirm for a path on `parent`: the `(archive_path, inner_path)`
/// split when `path` crosses into a CONFIRMED archive (the archive file itself
/// has an empty inner path), with the format it was confirmed as, else `None`.
///
/// Forks on `parent.supports_local_fs_access()`, ❌ never on whether the path
/// happens to open locally: a local parent takes a `std::fs` stat and sniff of
/// the archive's native file, and a remote one confirms through its own I/O
/// ([`confirm_remote_archive_boundary`]), so a direct-SMB parent never reads
/// through its possibly-hung OS mount. No archive-extension component means no
/// I/O at all.
pub async fn confirm_archive_boundary_on_parent(
    parent: &dyn Volume,
    path: &AppPath,
) -> Option<(AppPathBuf, RelativeAppPathBuf, ArchiveFormat)> {
    let (archive_path, inner_path) = archive_boundary_candidate_at(path)?;
    let format = if parent.supports_local_fs_access() {
        confirmed_format_on_disk(&archive_path)
    } else {
        confirm_remote_archive_boundary(parent, &archive_path).await
    }?;
    Some((archive_path, inner_path, format))
}

/// The format `archive_path` on a REMOTE `parent` is confirmed as, when it's a
/// real, browsable archive, confirmed through the parent's own I/O: the component
/// must be a FILE (a directory named `foo.zip` loses to normal navigation) whose
/// first [`ARCHIVE_MAGIC_PREFIX_LEN`] bytes (one tar block, covering a plain tar's
/// ustar magic at offset 257) carry the format's magic.
///
/// **Refuse typed on an unavailable primitive.** When the parent can't do a
/// positioned read (`NotSupported`) or the sniff hits a transient fault, the file
/// can't be ruled out, so it routes anyway: the archive layer re-attempts the
/// read while parsing and surfaces a clean typed "unreadable archive" rather than
/// mis-listing the file as a plain one, and it starts browsing for real, with no
/// code change, once the read works. Only a SUCCESSFUL read whose bytes don't
/// match (a genuinely mislabeled file) declines.
///
/// **A name the person ADDED has no format to fall back on**, so its bytes decide
/// alone (`crate::detect`): read by position, or from the start of a read stream on
/// a parent with no positioned reads (an entry of another archive). A read that
/// fails, or bytes no format reads, leave it a plain file.
pub async fn confirm_remote_archive_boundary(parent: &dyn Volume, archive_path: &AppPath) -> Option<ArchiveFormat> {
    match parent.get_metadata(archive_path).await {
        Ok(meta) if !meta.is_directory => {}
        // A real remote folder named `foo.zip`, a missing file, or a metadata
        // fault: don't route.
        _ => return None,
    }
    match verdict_at(archive_path)? {
        NameVerdict::Known(format) => match parent.read_range(archive_path, 0, ARCHIVE_MAGIC_PREFIX_LEN).await {
            Ok(bytes) => bytes_match_archive_magic(format, &bytes).then_some(format),
            // Can't sniff: route, and let the archive layer refuse typed.
            Err(_) => Some(format),
        },
        NameVerdict::Added => crate::detect::detect_format_on(parent, archive_path).await,
    }
}

#[cfg(test)]
#[path = "boundary_on_parent_test.rs"]
mod boundary_on_parent_test;
