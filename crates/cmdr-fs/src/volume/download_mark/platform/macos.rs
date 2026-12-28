//! macOS: Gatekeeper's `com.apple.quarantine` xattr. `ditto -x`, bsdtar, and Archive
//! Utility copy it onto every file AND folder they extract (verified for the first two,
//! `docs/notes/transfer-metadata-experiments-2026-10-11.md` § "The quirks").

use std::path::Path;

use crate::log_private::LogPrivate;

pub(crate) const MARK_XATTR: &str = crate::metadata::QUARANTINE_XATTR;

pub(crate) const MARKS_FOLDERS: bool = true;

pub(crate) fn read_archive_mark(archive: &Path) -> Option<Vec<u8>> {
    match xattr::get(archive, MARK_XATTR) {
        Ok(value) => value,
        Err(e) => {
            log::debug!(
                target: "copy",
                "extract quarantine: couldn't read it from {} ({e}); extracting without one",
                LogPrivate::file_path(archive),
            );
            None
        }
    }
}
