//! Linux: neither a mark for downloaded files that anything heeds, nor an App Nap.

use std::io;
use std::path::Path;

pub(crate) struct Awake;

pub(crate) fn mark_downloaded(_file: &Path) -> io::Result<()> {
    Ok(())
}

pub(crate) fn stay_awake() -> Awake {
    Awake
}
