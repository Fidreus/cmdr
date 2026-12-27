//! Connects the drives to an app: the gate's questions, answered from what the app handed in and
//! the ejects in flight.

use std::sync::Arc;

use cmdr_fs::volume::VolumeId;
use cmdr_index::IndexVolumeKind;

use super::drive_release::{DriveRelease, IndexDoor, Ticket};
use super::drives::Drives;
use super::eject;
use super::from_app::FromApp;

/// Connects the drives to `app`. Once per run, before anything can start a drive's index or eject
/// one: the ejects in flight tell the first app connected.
pub fn connect(app: FromApp) -> Drives {
    let app = Arc::new(app);
    let gate = DriveRelease::new(Arc::new(AppIndexDoor(Arc::clone(&app))), app.report_error);
    eject::tell(Arc::clone(&app.news), gate.clone());
    Drives::new(app, gate)
}

/// The gate's answers in the app: the real index, the eject flights, and the mount table.
struct AppIndexDoor(Arc<FromApp>);

impl IndexDoor for AppIndexDoor {
    fn volume_kind(&self, volume_id: &str) -> Option<IndexVolumeKind> {
        (self.0.index)().volume_kind(&VolumeId::from_wire(volume_id))
    }

    fn drives_to_resume(&self) -> Vec<VolumeId> {
        (self.0.index)().drives_to_resume()
    }

    fn start_resumed(&self, volume_id: String, ticket: Ticket) {
        let index = self.0.index;
        self.0.network.host.runtime().spawn(async move {
            let volume_id = VolumeId::from_wire(volume_id);
            match index().start_volume(&volume_id).await {
                Ok(outcome) => log::info!(target: "drive_release", "Resumed the index for {volume_id}: {outcome:?}"),
                Err(e) => {
                    log::warn!(target: "drive_release", "Resuming the index for {volume_id} didn't go through: {e}")
                }
            }
            drop(ticket);
        });
    }

    fn is_ejecting(&self, volume_id: &str) -> bool {
        eject::is_ejecting(volume_id)
    }

    fn is_listed(&self, volume_id: &str) -> bool {
        let Some(volume) = self.0.network.live.registry.get(volume_id) else {
            return false;
        };
        if !cmdr_fs::volume::VolumeScheme::of(volume_id).is_mount_backed() {
            return true;
        }
        cmdr_volumes::discovery::mount_text_of(volume.root()).is_some_and(|mount| eject::is_still_mounted(&mount))
    }
}
