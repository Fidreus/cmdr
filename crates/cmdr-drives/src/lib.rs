// The lint set this crate is held to lives in the workspace root's
// `[workspace.lints]`, opted into by `Cargo.toml`'s `lints.workspace = true`.
// `unused_crate_dependencies` can't go with them: it's judged per compilation
// unit, so it belongs on the lib alone. `missing_docs` and `unreachable_pub` are
// this crate's own contract, as in every crate whose surface is capped.
#![warn(unused_crate_dependencies)]
#![warn(unreachable_pub)]
#![deny(missing_docs)]

//! Volumes coming and going: Cmdr's own eject, the one door every index stop and start of a
//! removable drive goes through, what Cmdr does when the OS says a volume mounted, is about
//! to unmount, or has unmounted, and the watches on what the open listings show.
//!
//! It sits above `cmdr-volumes` (which volumes there are) and `cmdr-network` (the shares among
//! them), because letting go of a volume means telling both. What it needs of the running app comes
//! through [`from_app`], once at launch. See `CLAUDE.md` for must-knows and `DETAILS.md` for the map.

// The per-volume gate every app-side index stop of a removable drive and every
// non-root index start goes through.
pub mod drive_release;
// Why a volume left, for the panes to say or keep quiet about.
pub mod departures;
// What the app answers, and that with the gate: what everything here is handed.
pub mod drives;
pub mod from_app;
pub mod index_door;
pub mod news;
pub mod report;
// Volume teardown (USB/SD/DMG/SMB/MTP/ADB/SFTP/WebDAV) on every OS. What differs
// per OS (the unmount tool, ejectability, an SMB mount's disconnect) asks
// `eject/platform/`; the per-disk flight is macOS-only inside.
pub mod eject;
mod platform;

// The mount watchers and, on macOS, the unmount approver: `platform/mod.rs` documents each.
#[cfg(target_os = "macos")]
pub use platform::unmount_approver;
#[cfg(target_os = "windows")]
pub(crate) use platform::{let_go_for_eject, let_go_of_share_root, take_back_after_eject};
pub use platform::{let_go_if_unmounted, once_late_shares_are_known, start_volume_watcher, stop_volume_watcher};

// Which volumes are registered: the launch sweep, whether it's done, one mount at a time, and a
// failed operation that proves a mount is gone.
pub mod discovery;
pub mod mount_registration;
pub mod root_failure;
pub mod startup;
// What a volume is built with: each backend's live settings, and where nested archives unpack.
pub mod archive_scratch;
pub mod backend_settings;
// What the index asks about mounted volumes.
pub mod index_provider;
// Why a share's session couldn't be rebuilt, as the frontend hears it.
pub mod reconnect_error;

// What follows the open listings: their change watches, a repo's `.git`, a backup's snapshots.
pub mod git;
pub mod listing_side;
pub mod restic;
pub mod watcher;

#[cfg(any(test, feature = "testing"))]
#[allow(missing_docs, reason = "test scaffolding; what needs saying says it")]
pub mod testing;

#[cfg(test)]
mod inmemory_test;
#[cfg(all(test, target_os = "macos"))] // The FSEvents half of the watch
mod watcher_fsevents_test;
#[cfg(test)]
mod watcher_incremental_test;
#[cfg(all(test, not(target_os = "macos")))] // The `notify` half, which macOS doesn't build
mod watcher_notify_test;
#[cfg(test)]
mod watcher_test;
