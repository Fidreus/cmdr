//! What keeps a disk image from being read ([`DiskImageFault`]).

use serde::{Deserialize, Serialize};

/// Why a disk image (`.dmg`), or an item in one, can't be read. Rides on
/// `VolumeError::DiskImage`, so the frontend words each on its own: one wants a password
/// macOS can ask for, one wants another app, and one wants a fresh download.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub enum DiskImageFault {
    /// It's encrypted, and Cmdr has no way to unlock one.
    Encrypted,
    /// It's of a kind Cmdr doesn't read: a sparse image, a filesystem or a compression
    /// nothing here knows.
    Unsupported,
    /// Its bytes contradict themselves, or its own checksums.
    Damaged,
}
