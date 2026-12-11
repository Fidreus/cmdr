//! macOS: the live F-key mode is `IOHIDSystem`'s `HIDParameters.HIDFKeyMode`. Read from the
//! registry entry, written through an `IOHIDSystem` param connection. Neither needs sudo or
//! Accessibility, and neither touches the persisted `com.apple.keyboard.fnState` preference, so
//! System Settings keeps showing what the person chose (verified on macOS 27.2.1 (26B131), Apple
//! Silicon, read-back plus a hands-on F10 press, 2026-12-11; issue #1932). Reference
//! implementation: `Pyroh/Fluor`'s `FKeyManager.swift` (MIT).
//!
//! ❌ Never call `write_mode` from a test: it switches the real keyboard of whoever runs it.

use std::ffi::{CStr, c_char};
use std::ptr::NonNull;

use objc2_core_foundation::{CFDictionary, CFNumber, CFRetained, CFString, CFType};
use objc2_io_kit::{
    IOHIDSetCFTypeParameter, IOObjectRelease, IORegistryEntryCreateCFProperty, IORegistryEntryFromPath, IOServiceClose,
    IOServiceOpen, io_connect_t, io_registry_entry_t, kIOHIDFKeyModeKey, kIOHIDParamConnectType,
};

/// The HID system's registry path.
const HID_SYSTEM_PATH: &CStr = c"IOService:/IOResources/IOHIDSystem";

/// The registry property holding the HID system's live parameters.
const HID_PARAMETERS_KEY: &str = "HIDParameters";

/// `kIOMainPortDefault`: the default main port is `MACH_PORT_NULL`.
const MAIN_PORT_DEFAULT: libc::mach_port_t = 0;

pub(crate) fn is_supported() -> bool {
    true
}

pub(crate) fn read_mode() -> Option<u32> {
    let entry = hid_system()?;
    let key = CFString::from_str(HID_PARAMETERS_KEY);
    // SAFETY: `entry` is a live registry entry we hold a reference to, and `key` a live
    // `CFString`; the value comes back under the Create rule, which `CFRetained` balances.
    let parameters = unsafe { IORegistryEntryCreateCFProperty(entry, Some(&key), None, 0) };
    IOObjectRelease(entry);
    let parameters = parameters?.downcast::<CFDictionary>().ok()?;
    // SAFETY: `HIDParameters` is a dictionary keyed by `CFString`s (the IOKit HID parameter
    // names), and the typed view only changes how `get` spells its key and value.
    let parameters = unsafe { CFRetained::cast_unchecked::<CFDictionary<CFString, CFType>>(parameters) };
    let mode = parameters
        .get(&fkey_mode_key())?
        .downcast::<CFNumber>()
        .ok()?
        .as_i64()?;
    u32::try_from(mode).ok()
}

pub(crate) fn write_mode(mode: u32) -> Result<(), i32> {
    let entry = hid_system().ok_or(-1)?;
    let mut connect: io_connect_t = 0;
    #[allow(deprecated, reason = "libc says use mach2, but not worth a new dep for one call")]
    // SAFETY: `mach_task_self()` reads this task's own port, a plain load with no preconditions.
    let task = unsafe { libc::mach_task_self() };
    // SAFETY: `entry` is a live `IOHIDSystem` service, `task` names this task, and `connect` is a
    // valid out pointer the call fills on success.
    let opened = unsafe { IOServiceOpen(entry, task, kIOHIDParamConnectType, &raw mut connect) };
    IOObjectRelease(entry);
    if opened != 0 {
        return Err(opened);
    }
    let value = CFNumber::new_i32(i32::try_from(mode).map_err(|_| -1)?);
    // SAFETY: `connect` is the param connection opened above, the key a live `CFString`, and the
    // value a live `CFNumber`, the type `HIDFKeyMode` holds.
    let written = unsafe { IOHIDSetCFTypeParameter(connect, Some(&fkey_mode_key()), Some(value.as_ref())) };
    IOServiceClose(connect);
    if written == 0 { Ok(()) } else { Err(written) }
}

pub(crate) fn boot_session() -> Option<String> {
    let mut buffer = [0u8; 64];
    let mut len = buffer.len();
    // SAFETY: the name is NUL-terminated, `buffer` is writable for `len` bytes, and `len` is a valid
    // in/out pointer; no new value is passed.
    let read = unsafe {
        libc::sysctlbyname(
            c"kern.bootsessionuuid".as_ptr(),
            buffer.as_mut_ptr().cast(),
            &raw mut len,
            std::ptr::null_mut(),
            0,
        )
    };
    if read != 0 {
        return None;
    }
    let bytes = buffer.get(..len)?;
    let text = CStr::from_bytes_until_nul(bytes).ok()?.to_str().ok()?;
    (!text.is_empty()).then(|| text.to_string())
}

pub(crate) fn observe_activation(on_change: fn(bool)) {
    use objc2::MainThreadMarker;
    use objc2_app_kit::{
        NSApplication, NSApplicationDidBecomeActiveNotification, NSApplicationDidResignActiveNotification,
    };
    use objc2_foundation::{NSNotification, NSNotificationCenter};

    let Some(mtm) = MainThreadMarker::new() else {
        log::warn!(target: "fkey_mode", "Not on the main thread; F-keys won't follow app activation");
        return;
    };
    // ❗ The DEFAULT center: `NSApplication` posts its own activation there (see
    // `restricted_paths/mod.rs` for the verification). App-level, so the viewer and Settings
    // windows count as Cmdr: switching between Cmdr's own windows posts neither notification.
    let center = NSNotificationCenter::defaultCenter();
    let became_active = block2::RcBlock::new(move |_n: NonNull<NSNotification>| on_change(true));
    let resigned_active = block2::RcBlock::new(move |_n: NonNull<NSNotification>| on_change(false));
    // SAFETY: both names are valid notification name constants, the default center lives for the
    // whole process, and each block is a live `RcBlock` with the expected
    // `(NonNull<NSNotification>) -> ()` signature. The center retains the observers for the app's
    // lifetime; we never remove them, so dropping the returned tokens is intended.
    unsafe {
        center.addObserverForName_object_queue_usingBlock(
            Some(NSApplicationDidBecomeActiveNotification),
            None,
            None,
            &became_active,
        );
        center.addObserverForName_object_queue_usingBlock(
            Some(NSApplicationDidResignActiveNotification),
            None,
            None,
            &resigned_active,
        );
    }
    on_change(NSApplication::sharedApplication(mtm).isActive());
}

pub(crate) fn detach_guard(command: &mut std::process::Command) {
    std::os::unix::process::CommandExt::process_group(command, 0);
}

pub(crate) fn close_inherited_descriptors() {
    let Ok(entries) = cmdr_fs::dir_read::read_dir("/dev/fd") else {
        return;
    };
    let descriptors: Vec<i32> = entries
        .filter_map(|entry| entry.ok()?.file_name().to_str()?.parse().ok())
        .filter(|fd| *fd > 2)
        .collect();
    for fd in descriptors {
        // SAFETY: closes a descriptor number listed for this process, which nothing else in the
        // guard holds; one that's already gone (the listing's own) fails harmlessly with EBADF.
        unsafe {
            libc::close(fd);
        }
    }
}

/// The `IOHIDSystem` registry entry, retained; the caller releases it.
fn hid_system() -> Option<io_registry_entry_t> {
    let mut path = [0 as c_char; 512];
    for (slot, byte) in path.iter_mut().zip(HID_SYSTEM_PATH.to_bytes()) {
        *slot = *byte as c_char;
    }
    // SAFETY: `path` is a NUL-terminated `io_string_t`-sized buffer (the path is far shorter than
    // 512 bytes, and the rest stays zero), live for the call.
    let entry = unsafe { IORegistryEntryFromPath(MAIN_PORT_DEFAULT, (&raw mut path).cast()) };
    (entry != 0).then_some(entry)
}

fn fkey_mode_key() -> CFRetained<CFString> {
    CFString::from_str(kIOHIDFKeyModeKey.to_str().unwrap_or("HIDFKeyMode"))
}

#[cfg(test)]
mod tests {
    use super::*;

    // No test reads or writes the mode: a CI VM may have no keyboard to answer, and a write
    // switches the real keyboard of whoever runs it. David's manual QA covers both (`../DETAILS.md`).

    #[test]
    fn the_boot_session_is_stable_within_a_boot() {
        let first = boot_session().expect("kern.bootsessionuuid reads on every Mac");
        assert_eq!(boot_session().as_deref(), Some(first.as_str()));
    }
}
