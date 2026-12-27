//! Drives of a test's own: their registry, their gate, and a record of what they told the app. Two
//! tests that each hold one share none of these. What they still share is the ejects in flight and
//! the notes on why a volume left, both by volume id, so a test names volumes nobody else does, and
//! the listings (`listings.rs`).

mod listings;

use cmdr_fs::volume::VolumeId;
use std::ops::Deref;
use std::sync::{Arc, Mutex, OnceLock};

use cmdr_index::Index;
use cmdr_network::testing::OwnNetwork;

use super::drives::Drives;
use super::from_app::FromApp;
use super::index_door::connect;
use super::news::DriveNews;
use cmdr_fs::ignore_poison::IgnorePoison;
use cmdr_volumes::discovery::{DiscoverySources, RowSources};

/// What a test hands the handlers. Reads as the [`Drives`] it holds. ❗ Keep it bound for the whole
/// test: dropping it deletes the folder its network's lists are in.
pub struct OwnDrives {
    drives: Drives,
    /// What the network under it says about volumes, "the list changed" included.
    pub network: OwnNetwork,
    /// What the drives said.
    pub news: Arc<RecordedDriveNews>,
}

impl Default for OwnDrives {
    fn default() -> Self {
        Self::new()
    }
}

impl OwnDrives {
    /// With an empty registry of its own, no phone, and nothing busy.
    pub fn new() -> Self {
        let network = OwnNetwork::new();
        let news = Arc::new(RecordedDriveNews::default());
        let drives = connect(FromApp {
            network: network.clone(),
            news: Arc::clone(&news) as Arc<dyn DriveNews>,
            index,
            busy_volume_ids: Vec::new,
            device_of: |_| Box::pin(async { None }),
            row_sources,
            list_locations: || {
                cmdr_volumes::discovery::list_locations(DiscoverySources {
                    favorites: Vec::new(),
                    rows: row_sources(),
                })
            },
            git_portal: || Arc::clone(git().portal()),
            watches: watches().clone(),
            report_error: |_, _| {},
        });
        Self { drives, network, news }
    }
}

impl Deref for OwnDrives {
    type Target = Drives;

    fn deref(&self) -> &Drives {
        &self.drives
    }
}

/// The mount at `volume_path` left, as a mount watcher reports it.
pub fn volume_unmounted(drives: &Drives, volume_path: &str) {
    crate::platform::volume_unmounted(drives, volume_path);
}

/// An index with no host: nothing mounted, events dropped. One per process, as its instances are.
pub fn index() -> &'static Index {
    static INDEX: OnceLock<Index> = OnceLock::new();
    INDEX.get_or_init(|| Index::builder().build().expect("nothing builds this index but this"))
}

/// Rows with no icon and no share's name on them.
pub fn row_sources() -> RowSources {
    RowSources {
        fda_pending: false,
        share_label: cmdr_network::smb_share_label::mounted,
        icons: crate::platform::NO_ICONS,
    }
}

/// One thing the drives said.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Said {
    Mounted(String),
    Left {
        path: String,
        gone_id: Option<VolumeId>,
        served: Option<VolumeId>,
    },
    Moved {
        volume_id: VolumeId,
        old_root: String,
        new_root: String,
    },
    Ejecting(Vec<VolumeId>),
}

/// Everything the drives said, in order.
// DEFAULT-OK: nothing was said yet.
#[derive(Default)]
pub struct RecordedDriveNews(Mutex<Vec<Said>>);

impl RecordedDriveNews {
    pub fn said(&self) -> Vec<Said> {
        self.0.lock_ignore_poison().clone()
    }

    fn note(&self, said: Said) {
        self.0.lock_ignore_poison().push(said);
    }
}

impl DriveNews for RecordedDriveNews {
    fn volume_mounted(&self, volume_path: &str) -> Result<(), String> {
        self.note(Said::Mounted(volume_path.to_string()));
        Ok(())
    }

    fn volume_left(&self, volume_path: &str, gone_id: Option<VolumeId>, served: Option<&VolumeId>) {
        self.note(Said::Left {
            path: volume_path.to_string(),
            gone_id,
            served: served.cloned(),
        });
    }

    fn volume_moved(&self, volume_id: &VolumeId, old_root: &str, new_root: &str) {
        self.note(Said::Moved {
            volume_id: volume_id.clone(),
            old_root: old_root.to_string(),
            new_root: new_root.to_string(),
        });
    }

    fn ejecting_changed(&self, volume_ids: Vec<VolumeId>) {
        self.note(Said::Ejecting(volume_ids));
    }
}

pub use listings::*;

/// The SMB concurrency setting is one process-global atomic, so two tests that
/// both write it and then read it back have to take turns. Without this they
/// see each other's values and fail on whichever ran second.
static SETTING: Mutex<()> = Mutex::new(());

pub fn one_writer_at_a_time() -> std::sync::MutexGuard<'static, ()> {
    SETTING.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}
