//! Linux: no F-key mode Cmdr can switch. Keyboards that need Fn there do it in firmware or with a
//! kernel module option (`hid_apple fnmode`), which needs root.

pub(crate) use super::unsupported::{
    boot_session, close_inherited_descriptors, detach_guard, is_supported, observe_activation, read_mode, write_mode,
};
