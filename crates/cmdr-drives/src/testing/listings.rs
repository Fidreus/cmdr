//! One listing engine with the parts that follow it, over a registry whose routes ask them: what a
//! pane, a `.git`, or a backup is tested through.
//!
//! ❗ One per process, unlike [`OwnDrives`](super::OwnDrives): the engine and its parts each ask for
//! the other, so they're found by a function. Register volumes under an id no other test uses.

use std::future::Future;
use std::path::Path;
use std::pin::Pin;
use std::sync::{Arc, LazyLock};

use cmdr_fs::app_path::{AppPath, AppPathBuf};
use cmdr_fs::entry::FileEntry;
use cmdr_fs::volume::host::VolumeHost;
use cmdr_fs::volume::host::listings::ListingHost;
use cmdr_fs::volume::{DirectoryChange, DirectoryRead, ResolvedVolume, Volume, VolumeId, WatchCoverage};
use cmdr_git::GitPortal;
use cmdr_listing::host::{ListingVolumes, NoEvents, Unregistered};
use cmdr_listing::{ListingId, Listings};
use cmdr_restic::ResticRepos;
use cmdr_volumes::{RouteSources, VolumeManager};

use crate::git::wiring::GitBrowser;
use crate::index_provider::DriveProvider;
use crate::listing_side::ListingSide;
use crate::restic::wiring::ResticBrowser;
use crate::watcher::ListingWatches;

struct World {
    watches: ListingWatches,
    git: GitBrowser,
    restic: ResticBrowser,
    registry: VolumeManager,
}

static WORLD: LazyLock<World> = LazyLock::new(|| {
    let side: Arc<dyn ListingSide> = Arc::new(Side);
    World {
        watches: ListingWatches::new(Arc::clone(&side)),
        git: GitBrowser::new(Arc::clone(&side)),
        restic: ResticBrowser::new(side, registry),
        registry: VolumeManager::new(Arc::new(Routes)),
    }
});

static HOST: LazyLock<VolumeHost> = LazyLock::new(|| VolumeHost::builder().listings(Arc::new(Host)).build());

static LISTINGS: LazyLock<Listings> = LazyLock::new(|| {
    Listings::builder(Arc::new(Volumes), Arc::new(NoEvents))
        .overlay(git().overlay())
        .overlay(restic().overlay())
        .observer(watches().observer())
        .observer(git().observer())
        .observer(restic().observer())
        .build()
});

/// The listing engine, with every part here watching what it opens.
pub fn listings() -> &'static Listings {
    &LISTINGS
}

/// The change watches on [`listings`], whose OS streams are scripted unless a test asks for one.
pub fn watches() -> &'static ListingWatches {
    &WORLD.watches
}

/// The git browser, whose watcher is scripted.
pub fn git() -> &'static GitBrowser {
    &WORLD.git
}

/// The restic browser, whose streams are scripted.
pub fn restic() -> &'static ResticBrowser {
    &WORLD.restic
}

/// The registry [`listings`] reads through.
pub fn registry() -> &'static VolumeManager {
    &WORLD.registry
}

/// A volume host that answers listing questions from [`listings`].
pub fn host() -> VolumeHost {
    HOST.clone()
}

/// [`host`]'s answers alone, for a read that takes them.
pub fn listing_host() -> impl ListingHost {
    Host
}

/// What the index asks, over [`registry`], with no phone and no network.
pub fn index_provider() -> DriveProvider {
    DriveProvider {
        registry,
        network: || panic!("no test here dials"),
        resolve_mtp: |_, _, _| Box::pin(async { Err("no phones here".to_string().into()) }),
    }
}

/// A fixture's native path as the app path a pane would hand a volume or the route.
#[track_caller]
pub fn native_app_path(path: impl AsRef<Path>) -> AppPathBuf {
    AppPathBuf::from_native(path.as_ref()).expect("a fixture path is Unicode")
}

/// A volume in [`registry`] under an id other tests may use too, taken out again on drop.
pub struct TestVolumeRegistration {
    volume_id: VolumeId,
    previous: Option<Arc<dyn Volume>>,
}

impl TestVolumeRegistration {
    pub fn install(volume_id: &str, volume: Arc<dyn Volume>) -> Self {
        let volume_id = cmdr_fs::testing::test_volume_id(volume_id);
        let previous = registry().get(&volume_id);
        registry().force_register(&volume_id, volume);
        Self { volume_id, previous }
    }
}

impl Drop for TestVolumeRegistration {
    fn drop(&mut self) {
        match self.previous.take() {
            Some(previous) => registry().force_register(&self.volume_id, previous),
            None => registry().unregister(&self.volume_id),
        }
    }
}

struct Side;

impl ListingSide for Side {
    fn listings(&self) -> Listings {
        listings().clone()
    }

    fn host(&self) -> VolumeHost {
        host()
    }

    fn directory_changed(&self, volume_id: &VolumeId, parent: &AppPath, change: DirectoryChange) {
        directory_changed(volume_id, parent, change);
    }

    fn directory_deleted(&self, _listing_id: &ListingId, _path: &str) {}
}

/// A directory changed: the restic browser hears before the panes, as in the app.
pub fn directory_changed(volume_id: &VolumeId, parent: &AppPath, change: DirectoryChange) {
    restic().directory_changed(volume_id, parent, &change);
    listings().directory_changed(volume_id, parent, change);
}

struct Host;

impl ListingHost for Host {
    fn directory_changed(&self, volume_id: &VolumeId, parent: &AppPath, change: DirectoryChange) {
        directory_changed(volume_id, parent, change);
    }

    fn begin_directory_read(&self, volume_id: &VolumeId, parent: &AppPath) -> DirectoryRead {
        listings().begin_directory_read(volume_id, parent)
    }

    fn authoritative_listing(&self, volume_id: &VolumeId, path: &AppPath) -> Option<Vec<FileEntry>> {
        listings().authoritative_listing(volume_id, path)
    }

    fn volumes_with_open_listings(&self, volume_id_prefix: &str) -> Vec<VolumeId> {
        listings().volume_ids_with_listings(volume_id_prefix)
    }

    fn refresh_archive_listings<'a>(
        &'a self,
        volume_id: &'a VolumeId,
        archive_path: &'a AppPath,
    ) -> Pin<Box<dyn Future<Output = ()> + Send + 'a>> {
        Box::pin(async move { listings().refresh_archive_listings(volume_id, archive_path).await })
    }

    fn local_watch_coverage(&self, abs_path: &AppPath) -> WatchCoverage {
        watches().coverage_for_listings(&listings().listings_for_local_path(abs_path))
    }
}

struct Volumes;

impl ListingVolumes for Volumes {
    fn get(&self, volume_id: &VolumeId) -> Option<Arc<dyn Volume>> {
        registry().get(volume_id)
    }

    fn resolve<'a>(
        &'a self,
        volume_id: &'a VolumeId,
        path: &'a AppPath,
    ) -> Pin<Box<dyn Future<Output = ResolvedVolume> + Send + 'a>> {
        Box::pin(registry().resolve_to_list(volume_id.as_str(), path))
    }

    fn resolve_local_only(&self, volume_id: &VolumeId, path: &AppPath) -> ResolvedVolume {
        registry().resolve_local_only(volume_id.as_str(), path)
    }

    fn unregistered<'a>(
        &'a self,
        _volume_id: &'a VolumeId,
        _path: &'a AppPath,
    ) -> Pin<Box<dyn Future<Output = Unregistered> + Send + 'a>> {
        Box::pin(async { Unregistered::Gone })
    }
}

struct Routes;

impl RouteSources for Routes {
    fn volume_host(&self) -> VolumeHost {
        host()
    }

    fn git_portal_enabled(&self) -> bool {
        git().is_virtual_portal_enabled()
    }

    fn git_portal(&self) -> Arc<GitPortal> {
        Arc::clone(git().portal())
    }

    fn restic_repos(&self) -> Arc<ResticRepos> {
        Arc::clone(restic().repos())
    }

    fn panes_can_refresh(&self) -> bool {
        false
    }
}
