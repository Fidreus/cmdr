//! Windows' own change time isn't in `Metadata`, and without it an app that puts a file's date back would hide
//! a save. Its watcher hears no reads or clones either, so there's nothing to tell apart.

use std::fs::Metadata;

use super::Stamp;

pub(in crate::remote_edit) fn stamp(_metadata: &Metadata) -> Option<Stamp> {
    None
}
