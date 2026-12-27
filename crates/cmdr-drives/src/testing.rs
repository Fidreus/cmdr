//! Drives of a test's own: their registry, their gate, and a record of what they told the app. Two
//! tests that each hold one share none of these. What they still share is the ejects in flight and
//! the notes on why a volume left, both by volume id, so a test names volumes nobody else does.

mod listings;

use std::ops::Deref;
use std::sync::{Arc, Mutex, OnceLock};

use cmdr_fs::volume::VolumeId;
use cmdr_fs::volume::host::VolumeHost;
use cmdr_index::Index;
use cmdr_listing::Listings;
use cmdr_network::testing::OwnNetwork;

use super::drives::Drives;
use super::from_app::FromApp;
use super::index_door::connect;
use super::news::DriveNews;
use crate::git::wiring::GitBrowser;
use crate::listing_side::ListingSide;
use crate::watcher::ListingWatches;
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
        let side: Arc<dyn ListingSide> = Arc::new(NoListings(network.host.clone()));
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
            git_portal: || Arc::clone(portal()),
            watches: ListingWatches::new(side),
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
#[cfg(any(target_os = "macos", target_os = "windows"))]
pub fn volume_unmounted(drives: &Drives, volume_path: &str) {
    crate::platform::volume_unmounted(drives, volume_path);
}

/// An index with no host: nothing mounted, events dropped. One per process, as its instances are.
pub fn index() -> &'static Index {
    static INDEX: OnceLock<Index> = OnceLock::new();
    INDEX.get_or_init(|| Index::builder().build().expect("nothing builds this index but this"))
}

#[cfg(unix)]
const NO_ICONS: cmdr_volumes::discovery::RowIcons = |_| None;
#[cfg(windows)]
const NO_ICONS: cmdr_volumes::discovery::RowIcons = |_, _| {};

/// Rows with no icon and no share's name on them.
pub fn row_sources() -> RowSources {
    RowSources {
        fda_pending: false,
        share_label: cmdr_network::smb_share_label::mounted,
        icons: NO_ICONS,
    }
}

fn portal() -> &'static Arc<cmdr_git::GitPortal> {
    static GIT: OnceLock<GitBrowser> = OnceLock::new();
    GIT.get_or_init(|| GitBrowser::new(Arc::new(NoListings(VolumeHost::detached()))))
        .portal()
}

/// A listing side with no pane open.
struct NoListings(VolumeHost);

impl ListingSide for NoListings {
    fn listings(&self) -> Listings {
        Listings::detached()
    }

    fn host(&self) -> VolumeHost {
        self.0.clone()
    }

    fn directory_changed(
        &self,
        _volume_id: &VolumeId,
        _parent: &cmdr_fs::app_path::AppPath,
        _change: cmdr_fs::volume::DirectoryChange,
    ) {
    }

    fn directory_deleted(&self, _listing_id: &cmdr_listing::ListingId, _path: &str) {}
}

/// One thing the drives said.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Said {
    Mounted(String),
    Left {
        path: String,
        gone_id: Option<String>,
        served: Option<String>,
    },
    Moved {
        volume_id: String,
        old_root: String,
        new_root: String,
    },
    Ejecting(Vec<String>),
}

/// Everything the drives said, in order.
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
    fn volume_mounted(&self, volume_path: &str) {
        self.note(Said::Mounted(volume_path.to_string()));
    }

    fn volume_left(&self, volume_path: &str, gone_id: Option<String>, served: Option<&str>) {
        self.note(Said::Left {
            path: volume_path.to_string(),
            gone_id,
            served: served.map(ToString::to_string),
        });
    }

    fn volume_moved(&self, volume_id: &str, old_root: &str, new_root: &str) {
        self.note(Said::Moved {
            volume_id: volume_id.to_string(),
            old_root: old_root.to_string(),
            new_root: new_root.to_string(),
        });
    }

    fn ejecting_changed(&self, volume_ids: Vec<String>) {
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
