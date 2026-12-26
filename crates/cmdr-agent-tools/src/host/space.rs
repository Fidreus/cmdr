//! How full a volume is, as the host last measured it.

use cmdr_fs::volume::{SpaceInfo, VolumeId};

/// The host's space readings. A volume nothing watches reports none: a stale or guessed number
/// would be worse than silence.
pub trait Space: Send + Sync {
    /// `volume_id`'s capacity and free space as last polled, `None` when nothing watches it.
    fn space(&self, volume_id: &VolumeId) -> Option<SpaceInfo>;
}
