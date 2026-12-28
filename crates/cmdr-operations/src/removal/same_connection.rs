//! One volume on one connection to it: how long the numbers it gave its files say anything.

use std::sync::{Arc, Weak};

use cmdr_fs::volume::{Volume, VolumeId};

use super::super::state::WriteOperationState;

/// The connection that served a volume at one moment. A phone numbers its files anew each time it
/// connects, and another device can take the same volume id, so on another connection an old number may
/// name another file.
#[derive(Clone)]
pub(crate) struct SameConnection {
    volume_id: VolumeId,
    volume: Weak<dyn Volume>,
    generation: Option<u64>,
}

impl SameConnection {
    /// `None` when `volume` isn't what serves `volume_id`: nothing could tell later that it still is.
    pub(crate) fn of(state: &WriteOperationState, volume_id: &VolumeId, volume: &Arc<dyn Volume>) -> Option<Self> {
        let connection = Self::serving(volume_id, volume);
        connection.still_serves(state).then_some(connection)
    }

    /// The one that serves `volume_id` right now, `None` when nothing does.
    pub(crate) fn now(state: &WriteOperationState, volume_id: &VolumeId) -> Option<Self> {
        // Plain `get`: a connection is a drive's, whatever is routed over it.
        let volume = state.scope().host().volumes().get(volume_id)?;
        Some(Self::serving(volume_id, &volume))
    }

    fn serving(volume_id: &VolumeId, volume: &Arc<dyn Volume>) -> Self {
        Self {
            volume_id: volume_id.clone(),
            volume: Arc::downgrade(volume),
            generation: volume.connection_generation(),
        }
    }

    pub(crate) fn volume_id(&self) -> &VolumeId {
        &self.volume_id
    }

    /// Costs no request.
    pub(crate) fn still_serves(&self, state: &WriteOperationState) -> bool {
        state.scope().host().volumes().get(&self.volume_id).is_some_and(|now| {
            std::ptr::addr_eq(Arc::as_ptr(&now), self.volume.as_ptr()) && now.connection_generation() == self.generation
        })
    }
}
