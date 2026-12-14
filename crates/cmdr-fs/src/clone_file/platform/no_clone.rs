//! No copy-on-write clone here: the caller copies the bytes itself (on Linux,
//! `std::io::copy` between files rides `copy_file_range`, which may reflink).

use std::fs::File;
use std::io;
use std::path::Path;

pub(in crate::clone_file) fn clone_writable(original: &Path, clone: &Path) -> io::Result<Option<File>> {
    let _ = (original, clone);
    Ok(None)
}
