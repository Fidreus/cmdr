//! A writable copy-on-write clone of one file: the new file shares the
//! original's blocks, so cloning a 2 GB file writes nothing and takes a few
//! milliseconds. APFS has it (`clonefile(2)`); elsewhere [`clone_writable`]
//! answers `None` and the caller copies the bytes itself.
//!
//! The zip writer's lean append clones the archive before cutting it at its
//! table of contents (`crates/cmdr-archive/src/mutation/DETAILS.md` § "Adding
//! without rewriting").

use std::fs::File;
use std::io;
use std::path::Path;

mod platform;

/// Clones `original` to the NEW path `clone` (it must not exist), without
/// following a link at `original`, and opens the clone to read and write.
///
/// `Ok(Some)`: `clone` holds the original's bytes, the caller owns it, and it
/// is writable by its owner (mode `0o600`); it also wears the original's
/// extended attributes, which `clonefile(2)` copies. `Ok(None)`: no clone, and
/// nothing was created: the filesystem can't clone (not APFS, or across
/// volumes), this isn't macOS, or `original` carries user flags or an ACL,
/// which a clone would wear too, and a locked (`uchg`) or `deny delete` clone
/// could be neither written nor removed. `Err`: anything else; a clone made
/// before it is left for the caller's cleanup.
pub fn clone_writable(original: &Path, clone: &Path) -> io::Result<Option<File>> {
    platform::clone_writable(original, clone)
}
