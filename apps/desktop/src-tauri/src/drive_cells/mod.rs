//! The drives' cells that need the running app: its write engine, a phone it holds, its index over a
//! live share, a share macOS drops under a copy. Everything else about the drives is tested in
//! `crates/cmdr-drives`, over drives and listings of its own.

/// A drive with a backed-up folder's repo on it, for the write engine's, the viewer's, and the agent
/// tools' cells.
// POSIX fixture: `LocalPosixVolume`, source modes, symlinks, and a `mkfifo` (`libc`).
#[cfg(all(test, unix))]
pub(crate) mod backed_up_drive;
mod mtp_scan_oracle_tests;
mod restic_folder_size_test;
// Only macOS drops a share's mount under a running copy.
#[cfg(all(test, target_os = "macos"))]
mod share_back_live_test;
mod smb_index_scan_test;
// The media index's byte fetcher over a real `cmdr-smb` session, next to the
// index-scan cell above: both prove the app's own backend works with the index
// crate, which is a question only this side can build both halves of.
#[cfg(all(test, any(target_os = "macos", target_os = "linux")))]
mod smb_media_fetch_integration_test;
mod smb_scan_oracle_tests;
