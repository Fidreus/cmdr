//! Windows: no F-key mode Cmdr can switch. Laptops that need Fn do it in firmware (an Fn Lock key).

pub(crate) use super::unsupported::{
    boot_session, close_inherited_descriptors, detach_guard, is_supported, observe_activation, read_mode, write_mode,
};
