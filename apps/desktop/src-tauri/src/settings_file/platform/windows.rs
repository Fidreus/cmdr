//! Windows: a plain open. No pipe sits in a folder there, and opening one by its `\\\\.\\pipe\\` name
//! answers at once.

use std::fs::File;
use std::io;
use std::path::Path;

pub(crate) fn open_without_waiting(path: &Path) -> io::Result<File> {
    File::open(path)
}
