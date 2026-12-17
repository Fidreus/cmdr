//! Why an item stayed as it was, typed, and how a volume's answer maps onto it. Every
//! mapping reads a `VolumeError` variant and the OS's error CLASS, ❌ never a message.
//! `DETAILS.md` § "Skips".

use cmdr_fs::metadata::{AttributeRefusal, AttributeState, UserFlags};
use cmdr_fs::os_error::OsErrorClass;
use cmdr_fs::volume::VolumeError;

use crate::types::AttributeSkips;

/// One skip's reason: a field of [`AttributeSkips`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Skip {
    NotOwner,
    NoAccess,
    Locked,
    ReadOnlyVolume,
    Link,
    OtherDrive,
    Unreadable,
    Vanished,
    NotFullyApplied,
    Unavailable,
    Other,
}

impl Skip {
    /// Counts one of this reason in `tally`.
    pub(super) fn count_in(self, tally: &mut AttributeSkips) {
        let field = match self {
            Self::NotOwner => &mut tally.not_owner,
            Self::NoAccess => &mut tally.no_access,
            Self::Locked => &mut tally.locked,
            Self::ReadOnlyVolume => &mut tally.read_only_volume,
            Self::Link => &mut tally.link,
            Self::OtherDrive => &mut tally.other_drive,
            Self::Unreadable => &mut tally.unreadable,
            Self::Vanished => &mut tally.vanished,
            Self::NotFullyApplied => &mut tally.not_fully_applied,
            Self::Unavailable => &mut tally.unavailable,
            Self::Other => &mut tally.other,
        };
        *field = field.saturating_add(1);
    }
}

/// What a volume's refusal means for the walk.
#[derive(Debug)]
pub(super) enum Verdict {
    /// Skip this item, counted, and carry on.
    Skip(Skip),
    /// The person cancelled.
    Cancelled,
    /// The volume stopped answering: the operation fails (a per-item skip would count every
    /// item left as refused when the drive simply left).
    Fatal(VolumeError),
}

/// The verdict for a read or a write refused with `error`. `item` is the item's state as
/// read and the target the write asked for, when a write was refused: an `EPERM` is a lock
/// only when the item wears one the change kept.
pub(super) fn verdict_for(error: VolumeError, item: Option<(&AttributeState, &AttributeState)>) -> Verdict {
    if error.transport_fault().is_some() {
        return Verdict::Fatal(error);
    }
    match &error {
        VolumeError::Cancelled(_) => Verdict::Cancelled,
        VolumeError::NotFound(_) => Verdict::Skip(Skip::Vanished),
        VolumeError::ReadOnly(_) => Verdict::Skip(Skip::ReadOnlyVolume),
        VolumeError::NotSupported => Verdict::Skip(Skip::Unavailable),
        VolumeError::PermissionDenied { .. } => Verdict::Skip(permission_skip(&error, item)),
        _ => Verdict::Skip(Skip::Other),
    }
}

/// [`verdict_for`] for a write's typed refusal.
pub(super) fn write_verdict(refusal: AttributeRefusal, before: &AttributeState, target: &AttributeState) -> Verdict {
    match refusal {
        AttributeRefusal::Volume(error) => verdict_for(error, Some((before, target))),
        // A link (or another node) took the name since the read: not the item listed.
        AttributeRefusal::Link | AttributeRefusal::NotTheScannedItem => Verdict::Skip(Skip::Vanished),
    }
}

/// `EPERM` means "not the owner" OR "a lock says no", so the item's READ state decides,
/// ❌ never the errno alone. `EACCES`, and a backend's refusal with no errno (SFTP maps both
/// to one status), is no access.
fn permission_skip(error: &VolumeError, item: Option<(&AttributeState, &AttributeState)>) -> Skip {
    let locked = item.is_some_and(|(before, target)| wears_a_kept_lock(before, target));
    if locked {
        return Skip::Locked;
    }
    match error.os_class() {
        Some(OsErrorClass::NotPermitted) => Skip::NotOwner,
        _ => Skip::NoAccess,
    }
}

/// Whether `before` wears a lock the write to `target` didn't clear: a system lock (only an
/// administrator clears it), or Locked / append-only the change kept on.
fn wears_a_kept_lock(before: &AttributeState, target: &AttributeState) -> bool {
    let locks = UserFlags::LOCKED | UserFlags::APPEND_ONLY;
    before.system_locked || !before.flags.intersection(locks).intersection(target.flags).is_empty()
}

#[cfg(test)]
#[path = "skips_tests.rs"]
mod tests;
