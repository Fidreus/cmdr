//! Volume wiring: the backends and mount registration.
//!
//! The `Volume` trait itself, its sub-traits, the data types it exchanges, the
//! volume ID helpers, and the typed error classification all live in
//! `cmdr_fs::volume` — the index speaks in them and must not need the app. They
//! are re-exported here, so callers keep importing `volume::Volume`,
//! `volume::VolumeError`, `volume::smb_volume_id`, and so on unchanged.
//!
//! What stays app-side sits below: `backends` (what a caller reaching a backend
//! crate still has to know) and `mount_registration`. The process-wide registry
//! is `crate::volume_registry`, and teardown is `crate::volume_lifecycle`.

pub use cmdr_fs::volume::*;

// The backends are crates, imported by crate name; `backends/` keeps what a
// caller reaching one from the app still has to know.
pub mod backends;
// The one way a mount becomes a registered volume, shared by the startup sweep,
// the mount watcher, and the listing's last-chance adoption, on every OS: each
// reaches its mount table through `volumes::platform`.
pub(crate) mod mount_registration;
pub mod reconnect_error;
pub(crate) mod root_failure;
pub mod unlock;

/// [`cmdr_fs::deadline::io_budget`] for the volume registered as `volume_id`,
/// read at call time. An id nothing serves keeps `local`.
pub fn io_budget_for_volume(volume_id: &str, local: std::time::Duration) -> std::time::Duration {
    let state = crate::volume_registry::get_volume_manager()
        .get(volume_id)
        .and_then(|volume| volume.connection_state());
    cmdr_fs::deadline::io_budget(state, local)
}

#[cfg(test)]
mod inmemory_test;
#[cfg(test)]
mod mtp_scan_oracle_tests;
#[cfg(test)]
mod smb_index_scan_test;
// The media index's byte fetcher over a real `cmdr-smb` session, next to the
// index-scan cell above: both prove the app's own backend works with the index
// crate, which is a question only this side can build both halves of.
#[cfg(all(test, any(target_os = "macos", target_os = "linux")))]
mod smb_media_fetch_integration_test;
#[cfg(test)]
mod smb_scan_oracle_tests;
