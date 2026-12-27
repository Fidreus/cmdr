//! Windows has no modes: the folders sit in the profile (`AppData`, its `Temp`), whose access list
//! already keeps other standard users out and is inherited.

use std::io;
use std::path::Path;

use cmdr_fs::disk;

pub(super) fn private_dir(dir: &Path) -> io::Result<()> {
    match disk::create_dir(dir) {
        Err(e) if e.kind() == io::ErrorKind::AlreadyExists && disk::symlink_metadata(dir)?.is_dir() => Ok(()),
        made => made,
    }
}

pub(super) fn make_private(_path: &Path) -> io::Result<()> {
    Ok(())
}
