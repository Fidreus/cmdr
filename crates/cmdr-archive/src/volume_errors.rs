//! The one mapping from the reading core's [`ArchiveError`] onto [`VolumeError`].

use cmdr_fs::volume::{LockedContainer, VolumeError};

use crate::ArchiveError;

/// Maps the reading core's [`ArchiveError`] onto [`VolumeError`], typed only (no
/// message-string classification).
///
/// The path-shaped errors map to their native `VolumeError` twins so
/// path-aware callers keep working. Encryption maps to the typed
/// `NeedsPassword { wrong_attempt }` the frontend prompts on; the rejection
/// family (not-a-zip / unsupported / too-large) collapses to
/// `NotSupported`, damaged data to `ArchiveDamaged`, and a faulted byte
/// source to `IoError`: this is the mid-browse **backstop**. A listing words
/// all of them as one "damaged archive" copy
/// (`ListingErrorReason::ArchiveUnreadable`): `ArchiveDamaged` by its type, the
/// other two from the path at the listing seam (`listing_host/events.rs`). A
/// copy words `ArchiveDamaged` as its own "this archive entry is damaged".
pub(super) fn to_volume_error(err: ArchiveError) -> VolumeError {
    // EXHAUSTIVE on purpose (no wildcard): a new `ArchiveError` variant must fail
    // to compile here and force a conscious mapping, rather than silently
    // defaulting to `NotSupported`. A future non-rejection variant (say a
    // transient source error once remote-backed archives land) would be
    // mis-served by a catch-all.
    // This is the repo's compile-time-tripwire convention (see `analytics.rs`).
    match err {
        // Path-shaped errors keep their native `VolumeError` twins so path-aware
        // callers keep working.
        ArchiveError::NotFound(path) => VolumeError::NotFound(path),
        ArchiveError::IsADirectory(path) => VolumeError::IsADirectory(path),
        // A structurally broken archive or an entry whose bytes don't decode: a
        // fact about the data, typed so a copy says "damaged" with no Retry and
        // sends no error report (cmdr-reports#142).
        ArchiveError::Corrupt(message) => VolumeError::ArchiveDamaged(message.into()),
        // A live byte-source fault: a serious I/O condition on the path being read.
        ArchiveError::Io { detail, raw_os_error } => VolumeError::IoError {
            message: detail,
            raw_os_error,
        },
        // Password-protected: a typed signal the frontend prompts on (distinct
        // from the rejection family below so it never reads as "damaged"). No
        // password tried yet vs. a rejected one:
        ArchiveError::Encrypted => VolumeError::NeedsPassword {
            container: LockedContainer::Archive,
            wrong_attempt: false,
        },
        ArchiveError::WrongPassword => VolumeError::NeedsPassword {
            container: LockedContainer::Archive,
            wrong_attempt: true,
        },
        // The rejection family — "this backend can't or won't serve this
        // archive": not-a-zip, an unsupported codec, or a synthesized tree past
        // the node-count DoS cap. All collapse to `NotSupported`.
        // A multi-volume set without one of its parts: typed, naming the part,
        // so the listing and a copy both say which one to bring back.
        ArchiveError::MissingVolume(name) => VolumeError::MissingArchivePart(name),
        ArchiveError::NotAnArchive | ArchiveError::Unsupported(_) | ArchiveError::TooLarge(_) => {
            VolumeError::NotSupported
        }
    }
}
