//! Picks this OS's way to make a folder only the current user can enter.

#[cfg(unix)]
mod unix;
#[cfg(windows)]
mod windows;

#[cfg(unix)]
use unix as arm;
#[cfg(windows)]
use windows as arm;

use std::io;
use std::path::Path;

/// Makes `dir` (its parent exists), or takes the one there after closing it to everyone else. Refuses
/// a link, a file, and a folder that belongs to someone else.
pub(crate) fn private_dir(dir: &Path) -> io::Result<()> {
    arm::private_dir(dir)
}

/// Closes the file at `path` to everyone else, for one another program may have made.
pub(crate) fn make_private(path: &Path) -> io::Result<()> {
    arm::make_private(path)
}
