//! Whether a save goes to the place its file was read from: another server can answer under the same
//! volume id between two saves, with a file of the same size and date there.

use std::sync::Arc;

use cmdr_fs::volume::Volume;
use cmdr_fs::volume::host::same_place::{PlaceLook, PlaceNow};

use super::{Placing, Running, SaveOutcome};
use crate::archive_edit::{StepError, rerun_through_outages};
use crate::transfer::volume::PathRole;

impl Running {
    /// How the save ends if the volume leads to another place than `was`. ❗ Asked while the operation
    /// holds the volume to its place (`held_volumes.rs`), so from here on no reconnect leads anywhere
    /// else either.
    pub(super) async fn leads_elsewhere(&self, placing: &Placing<'_>, was: Option<&PlaceLook>) -> Option<SaveOutcome> {
        let was = was?;
        let fault = |error| StepError::at(placing.path, PathRole::Destination, error);
        let asked = || async { placing.volume.place_now(Some(was)).await.map_err(fault) };
        match rerun_through_outages(&self.state, &[placing.volume], placing.path, asked).await {
            Ok(PlaceNow::Same(_)) => None,
            Ok(PlaceNow::Another(_) | PlaceNow::NotTold) => Some(SaveOutcome::ServerAway),
            Err(stopped) => Some(placing.ended(stopped, placing.path).await),
        }
    }
}

/// `outcome`, with what to know the place by next time. Without comparing: it's where this
/// landed, still held to it.
pub(crate) async fn knowing_the_place(volume: &Arc<dyn Volume>, mut outcome: SaveOutcome) -> SaveOutcome {
    if let SaveOutcome::Landed(landed) = &mut outcome {
        landed.place_seen_at = crate::rt::now();
        if let Ok(PlaceNow::Same(place)) = volume.place_now(None).await {
            landed.place = Some(place);
        }
    }
    outcome
}
