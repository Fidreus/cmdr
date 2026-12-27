//! The few file steps the session store and the originals share. All blocking.

use std::io;
use std::path::Path;

use cmdr_fs::{clone_file, disk, private_file};

use crate::ids::ContentHash;

/// What the file at `path` holds, and its size.
pub(crate) fn hash_file(path: &Path) -> io::Result<(ContentHash, u64)> {
    ContentHash::of_reader(disk::open(path)?)
}

/// A private, independent copy of `from` at the new path `to`: a clone where the disk can, else the
/// bytes. On `Err`, nothing half-made is left at `to`; what was there before (`AlreadyExists`) stays.
pub(crate) fn private_copy(from: &Path, to: &Path) -> io::Result<()> {
    let copied = (|| {
        if clone_file::clone_writable(from, to)?.is_some() {
            return Ok(());
        }
        let mut source = disk::open(from)?;
        let mut target = private_file::create_new(to)?;
        io::copy(&mut source, &mut target).map(|_| ())
    })();
    if copied.as_ref().is_err_and(|e| e.kind() != io::ErrorKind::AlreadyExists) {
        let _ = disk::remove_file(to); // best effort: the error that matters is the copy's
    }
    copied
}

pub(crate) fn remove_if_there(path: &Path) -> io::Result<()> {
    match disk::remove_file(path) {
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(()),
        removed => removed,
    }
}
