//! Does the running code carry Cmdr's keychain access group? Asked of the code itself (`SecCode` for self, its
//! signature's entitlements), never of the keychain, so a keychain error can't pick the backend.
//!
//! Reading this is a hint for `select`, not the lock: the keychain refuses code without the group whatever this says
//! (AMFI, `-34018`), so a wrong "held" can only end in a fault and no grants.

use std::ffi::{c_int, c_void};

use core_foundation::array::CFArray;
use core_foundation::base::{CFType, TCFType};
use core_foundation::dictionary::{CFDictionary, CFDictionaryRef};
use core_foundation::string::{CFString, CFStringRef};
use security_framework::os::macos::code_signing::{Flags, SecCode};

use super::keychain_group::ACCESS_GROUP;
use crate::grants::store::select::GroupFact;

/// `errSecCSUnsigned`: the code has no signature, so no entitlements.
const UNSIGNED: c_int = -67062;
/// `kSecCSRequirementInformation`: the flag that also returns the entitlements dictionary.
const REQUIREMENT_INFORMATION: u32 = 4;

// `SecCodeCopySigningInformation` and the entitlements key, which `security-framework` doesn't bind.
#[link(name = "Security", kind = "framework")]
unsafe extern "C" {
    fn SecCodeCopySigningInformation(code: *const c_void, flags: u32, information: *mut CFDictionaryRef) -> c_int;
    static kSecCodeInfoEntitlementsDict: CFStringRef;
}

/// Whether this process's own signature lists [`ACCESS_GROUP`] under `keychain-access-groups`.
pub(super) fn own_group_fact() -> GroupFact {
    let Ok(code) = SecCode::for_self(Flags::NONE) else {
        return GroupFact::Unreadable;
    };
    let mut information: CFDictionaryRef = std::ptr::null();
    // SAFETY: `code` is a live `SecCodeRef`, accepted in place of a static code (`SecCode.h`), and `information` is
    // a valid out pointer the call only writes a retained dictionary into. Nothing unwinds across the boundary.
    let status =
        unsafe { SecCodeCopySigningInformation(code.as_CFTypeRef(), REQUIREMENT_INFORMATION, &raw mut information) };
    if status == UNSIGNED {
        return GroupFact::NotHeld;
    }
    if status != 0 || information.is_null() {
        return GroupFact::Unreadable;
    }
    // SAFETY: the dictionary came back under the Create rule, which the wrapper balances when it drops.
    let information = unsafe { CFDictionary::wrap_under_create_rule(information) };
    group_fact_of(&information)
}

fn group_fact_of(information: &CFDictionary) -> GroupFact {
    // SAFETY: the key is Security's own `extern "C"` global, read by value.
    let Some(entitlements) = value(information, unsafe { kSecCodeInfoEntitlementsDict }) else {
        // A signature with no entitlements at all.
        return GroupFact::NotHeld;
    };
    let Some(entitlements) = entitlements.downcast::<CFDictionary>() else {
        return GroupFact::Unreadable;
    };
    let key = CFString::new("keychain-access-groups");
    let Some(groups) = value(&entitlements, key.as_concrete_TypeRef()) else {
        return GroupFact::NotHeld;
    };
    let Some(groups) = groups.downcast::<CFArray>() else {
        return GroupFact::Unreadable;
    };
    let held = groups.iter().any(|item| {
        // SAFETY: the array owns its items (the Get rule) and outlives this borrow.
        let item = unsafe { CFType::wrap_under_get_rule(*item) };
        item.downcast::<CFString>().is_some_and(|name| name == ACCESS_GROUP)
    });
    if held { GroupFact::Held } else { GroupFact::NotHeld }
}

fn value(dictionary: &CFDictionary, key: CFStringRef) -> Option<CFType> {
    let found = dictionary.find(key.cast::<c_void>())?;
    // SAFETY: the dictionary owns the value (the Get rule) and outlives this borrow; the wrapper retains its own.
    Some(unsafe { CFType::wrap_under_get_rule(*found) })
}

#[cfg(test)]
mod tests {
    use super::*;
    use security_framework::os::macos::code_signing::SecStaticCode;

    /// The test binary is ad hoc or linker-signed with no entitlements: it can't hold the group, and says so
    /// rather than failing to read.
    #[test]
    fn a_test_binary_does_not_hold_the_group() {
        assert_eq!(own_group_fact(), GroupFact::NotHeld);
    }

    /// A real signed app's entitlements parse through the same path: this one holds `keychain-access-groups`
    /// (and not ours), so the answer is `NotHeld` by finding the key and not matching, not by missing it.
    #[test]
    fn a_signed_system_app_with_other_groups_is_not_held() {
        let url = core_foundation::url::CFURL::from_path("/System/Applications/Passwords.app", true);
        let Some(url) = url else { return };
        let Ok(code) = SecStaticCode::from_path(&url, Flags::NONE) else {
            return;
        };
        let mut information: CFDictionaryRef = std::ptr::null();
        // SAFETY: as in `own_group_fact`.
        let status = unsafe {
            SecCodeCopySigningInformation(code.as_CFTypeRef(), REQUIREMENT_INFORMATION, &raw mut information)
        };
        assert_eq!(status, 0);
        // SAFETY: the call above succeeded, so `information` is a retained dictionary (the Create rule).
        let information = unsafe { CFDictionary::wrap_under_create_rule(information) };
        // SAFETY: the key is Security's own `extern "C"` global, read by value.
        let entitlements = value(&information, unsafe { kSecCodeInfoEntitlementsDict });
        assert!(entitlements.is_some(), "a signed app has an entitlements dictionary");
        assert_eq!(group_fact_of(&information), GroupFact::NotHeld);
    }
}
