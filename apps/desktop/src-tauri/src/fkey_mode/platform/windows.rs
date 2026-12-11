//! Windows: no F-key mode Cmdr can switch. Laptops that need Fn do it in firmware (an Fn Lock key).

pub(crate) fn is_supported() -> bool {
    false
}

pub(crate) fn read_mode() -> Option<u32> {
    None
}

pub(crate) fn write_mode(_mode: u32) -> Result<(), i32> {
    Err(-1)
}

pub(crate) fn boot_session() -> Option<String> {
    None
}

pub(crate) fn observe_activation(_on_change: fn(bool)) {}

/// Never reached: nothing flips here, so no guard starts.
pub(crate) fn detach_guard(_command: &mut std::process::Command) {}

/// Never reached, for the same reason.
pub(crate) fn close_inherited_descriptors() {}
