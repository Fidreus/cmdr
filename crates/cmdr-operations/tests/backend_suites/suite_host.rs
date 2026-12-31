//! The host the suites run the engine under: one engine per test process over a
//! registry the cells fill, and the [`VolumeHost`] their backends report to.
//!
//! The app's cells that reuse these scenarios (a phone over MTP or ADB) compile them
//! beside a `suite_host` of their own, which answers from the app
//! (`apps/desktop/src-tauri/src/operations_host/backend_suites/suite_host.rs`). So a
//! file both sides compile reaches its host through `super::suite_host`, ❌ never through
//! something only one of them has.
//!
//! `suite_host_test.rs` holds what it answers in place, with no Docker: nearly every cell on
//! a live server stays green at a wrong width, or with a reconnect nobody hears.
//!
//! ❗ Where this answers less than the app's registry (nothing routes: a `.zip` is a
//! plain file), a cell that needs the routing stays in the app: `DETAILS.md` § "The
//! backend suites".

use cmdr_fs::testing::test_volume_id;
use std::num::NonZeroUsize;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, LazyLock};

use cmdr_fs::app_path::AppPath;
use cmdr_fs::volume::host::VolumeHost;
use cmdr_fs::volume::host::events::{VolumeConnection, VolumeEventSink};
use cmdr_fs::volume::host::same_place::{PlaceLook, SamePlace};
use cmdr_fs::volume::host::settings::{BackendName, BackendSettings};
use cmdr_fs::volume::{RoutedKind, Volume, VolumeId};
use cmdr_operation_log::rollback::VolumeLookup;
use cmdr_operations::Operations;
use cmdr_operations::host::testing::{FakeVolumes, PaneListings, RecordingEngineEvents};
use cmdr_operations::host::{OperationVolumes, VolumeAnswer};
use cmdr_operations::testing::TestOperationLog;

pub(crate) use super::smb_test_support::APP_DELETES_AT_ONCE;
use super::smb_test_support::{APP_ADB_WIDTH, APP_SMB_WIDTH};

/// The registry every engine here resolves its volume ids in.
static VOLUMES: LazyLock<SuiteVolumes> = LazyLock::new(SuiteVolumes::new);

/// The engine the cells of one test process share.
static ENGINE: LazyLock<Operations> = LazyLock::new(|| {
    Operations::builder(VOLUMES.0.clone(), Arc::new(RecordingEngineEvents::default()))
        .volume_host(volume_host())
        .build()
});

/// What the backends built here report to.
static HOST: LazyLock<VolumeHost> = LazyLock::new(|| {
    VolumeHost::builder()
        .listings(PaneListings::new())
        .events(Arc::new(ArrivalOnReconnect))
        .settings(Arc::new(AppWidths))
        .same_place(Arc::new(ByNumbers))
        .build()
});

/// Judges a share that's back, as the app does (`cmdr_network::smb_same_share`, which weighs more).
/// ❗ Without a judge nothing is ever proven, and an operation that names its share to the queue (a
/// save, a delete) waits out a dropped connection for good.
struct ByNumbers;

impl SamePlace for ByNumbers {
    fn is_the_same(&self, was: &PlaceLook, now: &PlaceLook) -> bool {
        let is_kept = |(name, number)| now.entries.get(name) == Some(number);
        was.own.is_some() && was.own == now.own && was.entries.iter().any(is_kept)
    }
}

/// How many operations an SMB volume runs at once here, the app's default until a
/// cell moves it.
static SMB_CONCURRENCY: AtomicUsize = AtomicUsize::new(APP_SMB_WIDTH);

/// The shared engine. Its cells keep ids, lanes, and volume names unique.
pub(crate) fn suite_engine() -> &'static Operations {
    &ENGINE
}

/// An engine of the cell's own over the same registry and host, journaling into `log`.
pub(crate) fn engine_journaling_into(log: &TestOperationLog) -> Operations {
    Operations::builder(VOLUMES.0.clone(), Arc::new(RecordingEngineEvents::default()))
        .volume_host(volume_host())
        .operation_log(log.log().clone())
        .build()
}

/// The registry both engines above resolve ids in.
pub(crate) fn volumes() -> &'static SuiteVolumes {
    &VOLUMES
}

/// That registry, for a cell that builds an engine with a seam of its own.
pub(crate) fn operation_volumes() -> Arc<dyn OperationVolumes> {
    VOLUMES.0.clone()
}

/// What an undo looks its volumes up in: that same registry.
pub(crate) fn volume_lookup() -> &'static SuiteVolumes {
    volumes()
}

/// The host to hand a backend a cell builds.
pub(crate) fn volume_host() -> VolumeHost {
    HOST.clone()
}

/// How many deletes a server has under way at once here: the app's default, or what a bench sets.
static DELETES_AT_ONCE: AtomicUsize = AtomicUsize::new(APP_DELETES_AT_ONCE);

pub(crate) fn set_delete_concurrency(value: usize) {
    DELETES_AT_ONCE.store(value, Ordering::Relaxed);
}

pub(crate) fn delete_concurrency() -> NonZeroUsize {
    NonZeroUsize::new(DELETES_AT_ONCE.load(Ordering::Relaxed)).unwrap_or(NonZeroUsize::MIN)
}

/// Sets how many operations an SMB volume runs at once, clamped as the app's setting is.
pub(crate) fn set_smb_concurrency(value: usize) {
    SMB_CONCURRENCY.store(value.clamp(1, 32), Ordering::Relaxed);
}

/// How many operations an SMB volume runs at once.
pub(crate) fn smb_concurrency() -> usize {
    SMB_CONCURRENCY.load(Ordering::Relaxed)
}

/// A registry the cells fill, retiring what leaves it as the app's does: an SMB volume's
/// watcher and reconnect loop stand down with its registration.
pub(crate) struct SuiteVolumes(Arc<FakeVolumes>);

impl SuiteVolumes {
    /// One that holds nothing yet, for a cell that hands the rollback planner its own.
    pub(crate) fn new() -> Self {
        Self(Arc::default())
    }

    /// Registers `volume` under `id`.
    pub(crate) fn register(&self, id: &VolumeId, volume: Arc<dyn Volume>) {
        self.0.register(id, volume);
    }

    /// Serves what's inside the zip at `under` through `archive`, as the app's routing does.
    pub(crate) fn route_archive(&self, under: &AppPath, archive: Arc<dyn Volume>) {
        self.0.route(under, RoutedKind::Archive, archive);
    }

    /// Tells `listener` each id that arrives, a reconnect in place included.
    pub(crate) fn on_arrival(&self, listener: impl Fn(&VolumeId) + Send + Sync + 'static) {
        self.0.on_volume_arrival(Box::new(listener));
    }

    /// Takes `id` out and retires its volume.
    pub(crate) fn unregister(&self, id: &str) {
        let left = VolumeLookup::get(&*self.0, &test_volume_id(id));
        self.0.unregister(&test_volume_id(id));
        if let Some(retirement) = left.as_ref().and_then(|volume| volume.retirement()) {
            retirement.retire();
        }
    }
}

impl VolumeLookup for SuiteVolumes {
    fn get(&self, volume_id: &VolumeId) -> Option<Arc<dyn Volume>> {
        VolumeLookup::get(&*self.0, volume_id)
    }

    fn serving<'a>(&'a self, volume_id: &'a VolumeId, path: &'a AppPath) -> VolumeAnswer<'a, Option<Arc<dyn Volume>>> {
        self.0.serving(volume_id, path)
    }
}

/// A registered volume's reconnect is an arrival, as in the app: the engine settles what a
/// stopped transfer left on a share once that share is back.
struct ArrivalOnReconnect;

impl VolumeEventSink for ArrivalOnReconnect {
    fn connection_changed(&self, volume_id: &VolumeId, connection: VolumeConnection) {
        if connection == VolumeConnection::Connected {
            VOLUMES.0.reconnected(volume_id);
        }
    }
}

/// The widths the app runs its backends at. SMB's is the one that's a setting, and the
/// other servers' four is `cmdr-fs`' built-in answer too. The app holds both to its own
/// table (`operations_host/backend_suites/suite_host.rs`).
pub(crate) struct AppWidths;

impl BackendSettings for AppWidths {
    fn max_concurrent_operations(&self, backend: BackendName) -> usize {
        match backend {
            "smb" => smb_concurrency(),
            "adb" => APP_ADB_WIDTH,
            _ => VolumeHost::detached().settings().max_concurrent_operations(backend),
        }
    }

    fn max_concurrent_deletes(&self) -> NonZeroUsize {
        delete_concurrency()
    }
}
