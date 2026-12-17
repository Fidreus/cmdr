//! macOS: `AEDeterminePermissionToAutomateTarget`, asked without prompting.
//! CoreServices' AE API has no Rust binding we carry, so the few symbols are
//! declared here.

use std::ffi::c_void;

/// `typeApplicationBundleID` (`'bund'`).
const TYPE_APPLICATION_BUNDLE_ID: u32 = u32::from_be_bytes(*b"bund");
/// `typeWildCard` (`'****'`): any event class and id.
const TYPE_WILD_CARD: u32 = u32::from_be_bytes(*b"****");
const FINDER_BUNDLE_ID: &[u8] = b"com.apple.finder";

/// `AEDesc`. ❗ `AEDataModel.h` wraps it in `#pragma pack(push, 2)`, so the
/// pointer sits at offset 4 (12 bytes total), not the natural 8.
#[repr(C, packed(2))]
pub(crate) struct AEDesc {
    descriptor_type: u32,
    data_handle: *mut c_void,
}

// SAFETY: the C signatures from `AE.framework`'s `AEDataModel.h` and
// `AppleEvents.h` (macOS 10.14+, below Cmdr's 10.15 floor). `AECreateDesc` copies
// `data_size` bytes from `data_ptr` into a new descriptor the caller frees with
// `AEDisposeDesc`; `AEDeterminePermissionToAutomateTarget` only reads `target`.
#[link(name = "CoreServices", kind = "framework")]
unsafe extern "C" {
    fn AECreateDesc(type_code: u32, data_ptr: *const c_void, data_size: isize, result: *mut AEDesc) -> i16;
    fn AEDisposeDesc(desc: *mut AEDesc) -> i16;
    fn AEDeterminePermissionToAutomateTarget(
        target: *const AEDesc,
        event_class: u32,
        event_id: u32,
        ask_user_if_needed: u8,
    ) -> i32;
}

/// The raw status for "may Cmdr send Finder any event", never prompting.
pub(crate) fn finder_status() -> Option<i32> {
    let mut target = AEDesc {
        descriptor_type: 0,
        data_handle: std::ptr::null_mut(),
    };
    // SAFETY: `FINDER_BUNDLE_ID` is a live static slice whose length is passed
    // alongside it, and `target` is a valid, writable `AEDesc` on this stack.
    let created = unsafe {
        AECreateDesc(
            TYPE_APPLICATION_BUNDLE_ID,
            FINDER_BUNDLE_ID.as_ptr().cast(),
            isize::try_from(FINDER_BUNDLE_ID.len()).expect("a 16-byte bundle id fits an isize"),
            &mut target,
        )
    };
    if created != 0 {
        return Some(i32::from(created));
    }
    // SAFETY: `target` was filled by the successful `AECreateDesc` above and is
    // only read; `0` is `false` for the C `Boolean`, so this never prompts.
    let status = unsafe { AEDeterminePermissionToAutomateTarget(&target, TYPE_WILD_CARD, TYPE_WILD_CARD, 0) };
    // SAFETY: `target` holds the descriptor `AECreateDesc` allocated, disposed
    // exactly once here.
    unsafe { AEDisposeDesc(&mut target) };
    Some(status)
}

#[cfg(test)]
mod tests {
    #[test]
    fn the_descriptor_matches_the_two_byte_packed_c_layout() {
        assert_eq!(size_of::<super::AEDesc>(), 12);
    }
}
