//! The index an eject flight test drives: nothing here touches a real one. Shared by the
//! macOS disk flight's tests, `real_image.rs`, whose resume pin runs the same gate against a
//! real disk image, and the Windows drive flight's tests.

use std::collections::HashSet;
use std::sync::{Arc, Mutex};

use cmdr_fs::volume::VolumeId;
use cmdr_index::{IndexVolumeKind, RemovableStop};

use crate::drive_release::{IndexDoor, Ticket};
use cmdr_fs::ignore_poison::IgnorePoison;

/// An index whose kind, intent, and starts a test writes and reads.
// DEFAULT-OK: an index that knows nothing yet, which is what every test starts from.
#[derive(Default)]
pub(in crate::eject) struct FakeIndex {
    indexing: Mutex<HashSet<VolumeId>>,
    intent: Mutex<HashSet<VolumeId>>,
    started: Mutex<Vec<VolumeId>>,
}

impl FakeIndex {
    /// The volume is indexing, and its intent says it should be.
    pub(in crate::eject) fn indexes(&self, volume_id: &VolumeId) {
        self.indexing.lock_ignore_poison().insert(volume_id.clone());
        self.intent.lock_ignore_poison().insert(volume_id.clone());
    }

    /// Every volume a resume started again, sorted.
    pub(in crate::eject) fn started(&self) -> Vec<VolumeId> {
        let mut started = self.started.lock_ignore_poison().clone();
        started.sort();
        started
    }

    /// The stop a release runs: it lets go of whatever this index has.
    pub(in crate::eject) fn stop(self: &Arc<Self>) -> impl Fn(&VolumeId) -> RemovableStop + Send + Sync + 'static {
        let index = Arc::clone(self);
        move |volume_id: &VolumeId| {
            if index.indexing.lock_ignore_poison().remove(volume_id) {
                RemovableStop::Released
            } else {
                RemovableStop::NothingToStop
            }
        }
    }
}

impl IndexDoor for FakeIndex {
    fn volume_kind(&self, volume_id: &VolumeId) -> Option<IndexVolumeKind> {
        self.indexing
            .lock_ignore_poison()
            .contains(volume_id)
            .then_some(IndexVolumeKind::LocalExternal)
    }

    fn drives_to_resume(&self) -> Vec<VolumeId> {
        self.intent.lock_ignore_poison().iter().cloned().collect()
    }

    fn start_resumed(&self, volume_id: VolumeId, ticket: Ticket) {
        self.started.lock_ignore_poison().push(volume_id);
        drop(ticket);
    }

    fn is_ejecting(&self, _volume_id: &VolumeId) -> bool {
        false
    }

    fn is_listed(&self, _volume_id: &VolumeId) -> bool {
        true
    }
}
