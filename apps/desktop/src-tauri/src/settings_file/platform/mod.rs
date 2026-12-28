//! How each OS opens a file someone picked without the open itself waiting. A platform seam:
//! `docs/guides/platform-seams.md`.

use std::fs::File;
use std::io;
use std::path::Path;

#[cfg_attr(target_os = "macos", path = "macos.rs")]
#[cfg_attr(target_os = "linux", path = "linux.rs")]
#[cfg_attr(target_os = "windows", path = "windows.rs")]
mod imp;

// The POSIX half macOS and Linux share.
#[cfg(unix)]
mod unix;

/// Every arm answers with these signatures (`docs/guides/platform-seams.md` § The shape).
fn _signatures() {
    let _: fn(&Path) -> io::Result<File> = open_without_waiting;
}

/// Opens the file at `path` for reading, and doesn't wait for a pipe nobody writes to. The caller
/// asks the handle what it opened.
pub(super) use imp::open_without_waiting;
