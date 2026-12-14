//! Picks this OS's clone: APFS's `clonefile` on macOS, none elsewhere.

#[cfg_attr(target_os = "macos", path = "macos.rs")]
#[cfg_attr(
    any(target_os = "linux", target_os = "windows", target_family = "wasm"),
    path = "no_clone.rs"
)]
mod imp;

/// [`super::clone_writable`]'s body on this OS.
pub(super) use imp::clone_writable;
