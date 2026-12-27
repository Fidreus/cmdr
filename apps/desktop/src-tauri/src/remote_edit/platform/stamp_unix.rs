//! Device, inode, size, and both times: a write moves the change time whatever an app does to the other.

use std::fs::Metadata;
use std::os::unix::fs::MetadataExt as _;
use std::time::Duration;

use super::Stamp;

pub(in crate::remote_edit) fn stamp(metadata: &Metadata) -> Option<Stamp> {
    let time = |seconds: i64, nanos: i64| {
        let whole = Duration::from_secs(u64::try_from(seconds).ok()?);
        Some(whole + Duration::from_nanos(u64::try_from(nanos).ok()?))
    };
    Some(Stamp {
        file: (metadata.dev(), metadata.ino()),
        size: metadata.len(),
        modified: time(metadata.mtime(), metadata.mtime_nsec())?,
        changed: time(metadata.ctime(), metadata.ctime_nsec())?,
    })
}
