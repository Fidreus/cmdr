//! Volumes under the name the app has for them, and what a password-locked one is unlocked by.
//!
//! The `Volume` trait itself, its sub-traits, the data types it exchanges, the
//! volume ID helpers, and the typed error classification all live in
//! `cmdr_fs::volume` — the index speaks in them and must not need the app. They
//! are re-exported here, so callers keep importing `volume::Volume`,
//! `volume::VolumeError`, `volume::smb_volume_id`, and so on unchanged.
//!
//! What stays app-side sits below: `backends` (what a caller reaching a backend
//! crate still has to know) and `unlock`, which reads a path the frontend sent. The
//! process-wide registry is `crate::volume_registry`; registering a mount and taking
//! one away are `cmdr_drives`.

use cmdr_fs::volume::VolumeId;
pub use cmdr_fs::volume::*;

// The backends are crates, imported by crate name; `backends/` keeps what a
// caller reaching one from the app still has to know.
pub mod backends;
pub mod unlock;

/// [`cmdr_fs::deadline::io_budget`] for the volume registered as `volume_id`,
/// read at call time. An id nothing serves keeps `local`.
pub fn io_budget_for_volume(volume_id: &VolumeId, local: std::time::Duration) -> std::time::Duration {
    let state = crate::volume_registry::get_volume_manager()
        .get(volume_id)
        .and_then(|volume| volume.connection_state());
    cmdr_fs::deadline::io_budget(state, local)
}
