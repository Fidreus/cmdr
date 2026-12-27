//! A refusal's skip comes from its variant, its errno's class, and the item's read state.

use cmdr_fs::error_detail::ErrorDetail;
use cmdr_fs::metadata::{AttributeState, DosAttributes, UserFlags};
use cmdr_fs::os_error::OsErrorClass;
use cmdr_fs::volume::{EntryKind, VolumeError};

use super::{Skip, Verdict, verdict_for};

fn state(flags: UserFlags, system_locked: bool) -> AttributeState {
    AttributeState {
        mode: Some(0o644),
        flags,
        dos: DosAttributes::NONE,
        kind: EntryKind::File,
        has_acl: false,
        system_locked,
        identity: None,
        owner: None,
    }
}

fn denied(class: Option<OsErrorClass>) -> VolumeError {
    VolumeError::PermissionDenied {
        path: "/x".into(),
        raw_os_error: class.and_then(OsErrorClass::host_code),
    }
}

/// What a refusal carrying "not permitted" (Unix's `EPERM`) counts as on an item no lock
/// explains: not the owner. Windows numbers no such code, so there the same refusal arrives
/// with none and counts as no access, the bucket for every Windows `ERROR_ACCESS_DENIED`.
fn eperm_without_a_lock() -> Skip {
    if OsErrorClass::NotPermitted.host_code().is_some() {
        Skip::NotOwner
    } else {
        Skip::NoAccess
    }
}

fn skip_of(verdict: Verdict) -> Option<Skip> {
    match verdict {
        Verdict::Skip(skip) => Some(skip),
        Verdict::Cancelled | Verdict::Fatal(_) => None,
    }
}

#[test]
fn eperm_on_an_unlocked_item_is_not_owner() {
    let plain = state(UserFlags::NONE, false);
    let verdict = verdict_for(denied(Some(OsErrorClass::NotPermitted)), Some((&plain, &plain)));
    assert_eq!(skip_of(verdict), Some(eperm_without_a_lock()));
}

#[test]
fn eperm_on_an_item_still_locked_after_the_change_is_locked() {
    let locked = state(UserFlags::LOCKED, false);
    let verdict = verdict_for(denied(Some(OsErrorClass::NotPermitted)), Some((&locked, &locked)));
    assert_eq!(skip_of(verdict), Some(Skip::Locked));
}

/// The change cleared Locked, so the lock isn't why: someone else owns it.
#[test]
fn eperm_on_an_item_the_change_unlocks_is_not_owner() {
    let locked = state(UserFlags::LOCKED, false);
    let unlocked = state(UserFlags::NONE, false);
    let verdict = verdict_for(denied(Some(OsErrorClass::NotPermitted)), Some((&locked, &unlocked)));
    assert_eq!(skip_of(verdict), Some(eperm_without_a_lock()));
}

#[test]
fn a_system_lock_is_locked_whatever_the_change() {
    let system = state(UserFlags::NONE, true);
    let verdict = verdict_for(denied(Some(OsErrorClass::NotPermitted)), Some((&system, &system)));
    assert_eq!(skip_of(verdict), Some(Skip::Locked));
}

#[test]
fn eacces_and_a_refusal_with_no_errno_are_no_access() {
    let plain = state(UserFlags::NONE, false);
    for error in [denied(Some(OsErrorClass::AccessDenied)), denied(None)] {
        assert_eq!(
            skip_of(verdict_for(error, Some((&plain, &plain)))),
            Some(Skip::NoAccess)
        );
    }
}

#[test]
fn each_typed_refusal_maps_to_its_skip() {
    let cases = [
        (VolumeError::NotFound("/x".into()), Skip::Vanished),
        (VolumeError::ReadOnly("/x".into()), Skip::ReadOnlyVolume),
        (VolumeError::NotSupported, Skip::Unavailable),
        (VolumeError::AlreadyExists("/x".into()), Skip::Other),
    ];
    for (error, skip) in cases {
        assert_eq!(skip_of(verdict_for(error, None)), Some(skip));
    }
}

/// A volume that stopped answering fails the operation: a skip per item left would read as
/// thousands of refusals when the drive simply left.
#[test]
fn a_dropped_connection_ends_the_walk() {
    let verdict = verdict_for(VolumeError::DeviceDisconnected(ErrorDetail::from("gone")), None);
    assert!(matches!(verdict, Verdict::Fatal(_)), "{verdict:?}");
}
