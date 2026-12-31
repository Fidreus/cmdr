//! Whether an answer to a clash question still holds: what stood at the destination as the question
//! went out ([`AskedAbout`]), and the look taken once more when the answer is in. Both engines'
//! resolvers ask here. `../DETAILS.md` § "The item a clash was asked about".

use std::path::Path;

use cmdr_fs::app_path::AppPath;
use cmdr_fs::volume::{Volume, VolumeError};

use super::host::EngineHost;
use super::rename::SeenItem;
use super::types::ConflictResolution;

/// What stood at a clash's destination, `None` when nothing did.
///
/// ❗ Take it BEFORE reading the facts the question shows: a change between the two then asks once too
/// often, never once too seldom.
pub(super) struct AskedAbout(Option<SeenItem>);

impl AskedAbout {
    /// The item on a local disk. Blocking.
    pub(super) fn on_disk(path: &Path) -> std::io::Result<Self> {
        match SeenItem::of_local(path) {
            Ok(seen) => Ok(Self(Some(seen))),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(Self(None)),
            Err(error) => Err(error),
        }
    }

    /// The item on a volume, asked of the drive now.
    pub(super) async fn on_volume(host: &EngineHost, volume: &dyn Volume, path: &AppPath) -> Result<Self, VolumeError> {
        match SeenItem::at(host, volume, path).await {
            Ok(seen) => Ok(Self(Some(seen))),
            Err(VolumeError::NotFound(_)) => Ok(Self(None)),
            Err(error) => Err(error),
        }
    }

    /// Whether nothing was there.
    pub(super) fn is_gone(&self) -> bool {
        self.0.is_none()
    }

    /// Whether what's there `now` may go on an answer about this item: it's the same one. Ask
    /// [`is_gone`](Self::is_gone) first, which leaves nothing to replace.
    pub(super) fn covers(&self, now: &Self) -> bool {
        now.0 == self.0
    }
}

/// Whether an answer needs the second look. Skip and Rename leave whatever is there alone, and the
/// resolvers refuse a Stop.
pub(super) fn needs_another_look(answer: ConflictResolution) -> bool {
    match answer {
        ConflictResolution::Overwrite | ConflictResolution::OverwriteSmaller | ConflictResolution::OverwriteOlder => {
            true
        }
        ConflictResolution::Skip | ConflictResolution::Rename | ConflictResolution::Stop => false,
    }
}
