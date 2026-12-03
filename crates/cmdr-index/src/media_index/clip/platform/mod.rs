//! The OS component of a CLIP stamp, per OS: macOS names its real version; elsewhere a fixed
//! token (CLIP only runs on macOS anyway).

#[cfg_attr(target_os = "macos", path = "macos.rs")]
#[cfg_attr(target_os = "linux", path = "linux.rs")]
#[cfg_attr(target_os = "windows", path = "windows.rs")]
mod imp;

const _: fn() -> String = os_version;

/// The OS version component of the stamp. An OS upgrade recompiles `.mlmodelc` and can drift
/// ANE output, so a new version must re-embed.
pub(super) use imp::os_version;
