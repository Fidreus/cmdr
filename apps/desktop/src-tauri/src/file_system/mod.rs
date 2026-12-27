//! File system module - operations, watchers, volumes, and providers.
//!
//! What a person does with a file beyond copying it (opening, tagging, the cloud's actions) is
//! `crates/cmdr-file-tools`, whose modules read from here as if they were this one's.

pub mod archive_scratch;
pub mod backend_settings;
/// Whether the startup sweep has registered every discovered volume yet.
pub(crate) mod discovery;
pub mod git;
/// The app's `VolumeProvider`: what the index asks about mounted volumes.
pub(crate) mod index_provider;
/// What the watches, the git browser, and the restic browser ask of the app.
pub(crate) mod listing_side;
pub mod restic;
/// Which volumes are registered at launch.
pub(crate) mod startup;
#[cfg(all(test, target_os = "macos"))] // Finder tags are a macOS xattr
mod tags_io_integration_test;
/// The app's side of the file tools: their events, their files, and their one panel.
pub(crate) mod tool_wiring;
pub mod volume;
pub(crate) mod watcher;

/// The file tools, each under its own name.
pub(crate) use cmdr_file_tools::*;

// Re-export volume types (some not used externally yet)
pub use backend_settings::set_smb_concurrency;
#[allow(unused_imports, reason = "Public API re-exports for future use")]
pub use volume::{
    BatchScanResult, CopyScanResult, InMemoryVolume, MutationEvent, ScanConflict, SourceItemInfo, SpaceInfo, Volume,
    VolumeError,
};
pub use watcher::update_debounce_ms;

#[cfg(all(test, target_os = "macos"))] // The FSEvents half of the watch
mod watcher_fsevents_test;
#[cfg(test)]
mod watcher_incremental_test;
#[cfg(all(test, not(target_os = "macos")))] // The `notify` half, which macOS doesn't build
mod watcher_notify_test;
#[cfg(test)]
mod watcher_test;
