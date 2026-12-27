//! Windows: the Mark of the Web, an alternate data stream that SmartScreen and Office's Protected View
//! read. No App Nap here.

use std::ffi::OsString;
use std::fs::Metadata;
use std::io;
use std::path::Path;

use super::Stamp;

/// Zone 3 is the internet. ❌ No `HostUrl`: it would write the server's address into the file.
const MARK: &[u8] = b"[ZoneTransfer]\r\nZoneId=3\r\n";

pub(crate) struct Awake;

/// Fails on a disk without alternate streams (exFAT), where no download has the mark.
pub(crate) fn mark_downloaded(file: &Path) -> io::Result<()> {
    let mut stream: OsString = file.as_os_str().to_owned();
    stream.push(":Zone.Identifier");
    std::fs::write(stream, MARK)
}

pub(crate) fn stay_awake() -> Awake {
    Awake
}

/// None: the change time isn't in `Metadata`, and without it an app that puts a file's date back would hide a save.
pub(in crate::remote_edit) fn stamp(_metadata: &Metadata) -> Option<Stamp> {
    None
}
