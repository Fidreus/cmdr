//! Windows: the drive watcher.

pub(crate) mod watcher;

/// Nothing comes late: the mount table lists every share.
pub fn once_late_shares_are_known(_pass: impl FnOnce() + Send + 'static) {}

/// Every unmount has its own event, which takes the volume with it.
pub fn let_go_if_unmounted(_mount_path: &str) {}
