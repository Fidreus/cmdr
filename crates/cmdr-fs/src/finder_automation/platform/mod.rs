//! Picks this OS's reader for the stored Finder-automation answer.

#[cfg_attr(target_os = "macos", path = "macos.rs")]
#[cfg_attr(
    any(target_os = "linux", target_os = "windows", target_family = "wasm"),
    path = "none.rs"
)]
mod imp;

const _: fn() -> Option<i32> = finder_status;

/// `AEDeterminePermissionToAutomateTarget`'s raw status for "may Cmdr send Finder
/// any event", never prompting; `None` where there's no Finder.
pub(super) use imp::finder_status;
