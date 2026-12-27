//! MTP connection management.
//!
//! Manages device connections with a global registry. Each connected device
//! maintains an active MTP session until disconnected or unplugged.
//!
//! ## File watching
//!
//! MTP devices support event notifications via USB interrupt endpoints. When a
//! device is connected, we start a background task that polls for events using
//! `device.next_event()`. Events like ObjectAdded, ObjectRemoved, and ObjectInfoChanged
//! trigger incremental `directory-diff` events to the frontend, using the same
//! unified diff system as local file watching. This provides smooth UI updates
//! without full directory reloads.

mod bulk_ops;
mod cache;
/// The path cache's bookkeeping, with no device.
#[cfg(test)]
mod cache_test;
mod connect;
mod connect_gate;
mod dates;
mod directory_ops;
pub(crate) mod errors;
mod event_loop;
pub mod events;
mod file_ops;
mod handle_resolver;
/// What this layer tells the analytics and registrar seams, against a real device.
#[cfg(all(test, feature = "virtual-device"))]
mod host_seam_test;
/// Many callers listing one folder at once, and the device answering once.
#[cfg(all(test, feature = "virtual-device"))]
mod listing_test;
/// The session-free cells: the manager's own bookkeeping and the free functions
/// beside it.
#[cfg(test)]
mod manager_test;
pub(crate) mod mutation_ops;
/// Every test here drives a virtual MTP device, so it carries that feature gate.
#[cfg(all(test, feature = "virtual-device"))]
mod path_cache_sync_test;
/// Who holds the device during a streamed read, windowed and held-open.
#[cfg(all(test, feature = "virtual-device"))]
mod read_session_test;
/// How much one read call takes from a download, against a scripted one.
#[cfg(test)]
mod read_window_test;
mod resolve;
/// Path → handle resolution on a cache miss: the heal, and the typed not-found.
#[cfg(all(test, feature = "virtual-device"))]
mod resolve_test;
/// Two siblings answering to one name.
#[cfg(all(test, feature = "virtual-device"))]
mod same_name_test;
mod scan_listing;
mod scheduler;
mod session_reset;
/// A cached handle that no longer names the object at its path.
#[cfg(all(test, feature = "virtual-device"))]
mod stale_handle_test;
mod storage_ops;
pub(crate) mod storage_path;
/// The manager and the recording registrar this crate's own device cells drive.
#[cfg(test)]
pub(crate) mod testing;
pub(crate) mod twins;
/// What an upload leaves on the device when its source stops early.
#[cfg(all(test, feature = "virtual-device"))]
mod upload_test;
/// Who holds the device we couldn't open. macOS-only: it's the one platform
/// where a system daemon takes MTP devices out from under us.
#[cfg(target_os = "macos")]
mod usb_owner;
mod volume_registrar;

use cache::{EVENT_DEBOUNCE_MS, EventDebouncer, ListingCache, PathHandleCache};
use dates::convert_mtp_datetime;
pub use errors::MtpConnectionError;
use errors::map_mtp_error;
#[cfg(any(test, feature = "testing"))]
pub use events::RecordingMtpDeviceEvents;
pub use events::{MtpDeviceEvent, MtpDeviceEvents, no_device_events};
pub(crate) use file_ops::{MtpReadSession, ReadPacing, UploadedFile};
pub use handle_resolver::ResolvedMtpObject;
use scheduler::{DevicePriorityGate, ForegroundGuard};
pub use volume_registrar::MtpVolumeRegistrar;

use cmdr_fs::app_path::AppPathBuf;
use cmdr_fs::volume::host::VolumeHost;
use log::{error, info};
use mtp_rs::MtpDevice;
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use std::sync::{Arc, RwLock, Weak};
use std::time::Duration;
use tokio::sync::{Mutex, broadcast};

use crate::types::{MtpDeviceInfo, MtpStorageInfo};

/// How long an op waits for the per-device lock before giving up.
///
/// This bounds QUEUEING behind another op on the same device, never a device
/// response: waiting on a `tokio::Mutex` holds nothing on the wire, so timing it
/// out abandons nothing. That's why this is the ONE wall-clock timeout left in
/// this module (see the `CLAUDE.md` guardrail).
///
/// It's generous because device ops are no longer capped at 30 s: a 2,000-entry
/// folder listing is 2,000 `GetObjectInfo` round trips and legitimately runs for
/// minutes. Too short a wait here would fail a queued nav that was only ever
/// waiting its turn.
const DEVICE_LOCK_WAIT_SECS: u64 = 300;

/// How a streamed MTP read spreads a file over device transactions, and the
/// most one `read_next_window` call returns.
///
/// Windows follow mtp-rs's default pacing: each `GetPartialObject64` is sized
/// from the measured link speed to take about `DEFAULT_MAX_CANCEL_DELAY` (2 s),
/// so a listing queued behind a copy waits about that long on a slow cable as
/// much as on a fast one. If 2 s proves too slow for browsing during a copy,
/// the next step is `MaxCancelDelay(Duration::from_secs(1))`.
///
/// A time-paced window can run to tens of MiB on a fast link, so the per-call
/// memory bound is its own number: 8 MiB plus one 64 KiB chunk, on both the
/// windowed and the held-open path. The volume backend's read stream reads this
/// at open, and a test swaps in small fixed windows. The decision and its why:
/// [DETAILS.md](DETAILS.md) § "Bounded-window reads".
pub(crate) const MTP_READ_PACING: ReadPacing = ReadPacing {
    download: mtp_rs::DownloadPacing::MaxCancelDelay(mtp_rs::DEFAULT_MAX_CANCEL_DELAY),
    call_limit: 8 * 1024 * 1024,
};

/// Why an MTP device was disconnected.
///
/// Surfaced on the `mtp-device-disconnected` event so logs and UI can
/// distinguish a deliberate user action from a USB-level removal (unplug,
/// I/O error, etc.). Previously every disconnect was reported as `"user"`,
/// which made unstable-USB sessions read like the user kept pulling the cable.
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, specta::Type)]
#[serde(rename_all = "snake_case")]
pub enum MtpDisconnectReason {
    /// User explicitly disconnected (toggled MTP off in settings).
    User,
    /// The device was removed: USB hotplug saw it gone, or the event loop
    /// reported `Error::Disconnected`. Includes hard unplugs and I/O-level
    /// drops (cable, port, phone-side USB stack).
    Removed,
}

/// Whether a connect also runs the device's change watch.
///
/// The two halves an `Option<AppHandle>` used to carry at once: where lifecycle
/// events go, and whether to poll the device. They're separate questions, and a
/// caller driving a session directly wants a real events sink with no polling.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DeviceWatch {
    /// Poll the device for object and storage events, so open panes and the file
    /// index follow what changes on the phone. What the running app asks for.
    Live,
    /// Don't poll. For a test or a tool driving the session itself: there are no
    /// panes to keep fresh, and a loop reacting to the caller's own writes would
    /// race the reads it is making. A virtual device queues a
    /// `StorageInfoChanged` for every file that lands in its backing directory,
    /// so a watched fixture drops the cached storage handle under a test that is
    /// counting round trips.
    Off,
}

/// Information about an object on the device (returned after creation).
#[derive(Debug, Clone, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct MtpObjectInfo {
    /// Object handle.
    pub handle: u32,
    /// Object name.
    pub name: String,
    /// Virtual path on device.
    pub path: String,
    /// Whether it's a directory.
    pub is_directory: bool,
    /// Size in bytes (None for directories).
    pub size: Option<u64>,
}

/// Information about a connected device, including its storages.
#[derive(Debug, Clone, serde::Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct ConnectedDeviceInfo {
    /// Device information.
    pub device: MtpDeviceInfo,
    /// Available storages on the device.
    pub storages: Vec<MtpStorageInfo>,
}

/// Internal entry for a connected device.
///
/// Fields are private but accessible from child modules (event_loop, directory_ops, etc.).
struct DeviceEntry {
    /// The MTP device handle (wrapped in Arc for shared access).
    device: Arc<Mutex<MtpDevice>>,
    /// Device metadata.
    info: MtpDeviceInfo,
    /// Cached storage information.
    storages: Vec<MtpStorageInfo>,
    /// Path-to-handle cache per storage.
    path_cache: RwLock<HashMap<u32, PathHandleCache>>,
    /// Directory listing cache per storage.
    listing_cache: RwLock<HashMap<u32, ListingCache>>,
    /// The folders, by storage, whose last listing left out an object the device wouldn't describe
    /// ([`MtpConnectionManager::lists_short`]). Outlives the listing cache's TTL.
    short_listings: RwLock<HashSet<(u32, AppPathBuf)>>,
    /// Foreground/background priority arbiter for device access. Foreground ops
    /// (nav, copy, delete, visible-folder resolves) take a `ForegroundGuard`
    /// before touching the device; the background index scan yields to them at
    /// every unit boundary. See `scheduler.rs`.
    priority_gate: DevicePriorityGate,
    /// `mtp_rs::Storage` handles resolved for this device, keyed by storage id.
    ///
    /// `MtpDevice::storage()` is a real `GetStorageInfo` USB round trip, so the
    /// bounded-read path (`read_range_direct`) resolves each storage once and
    /// reuses the handle. A `Storage` is `{ Arc<dyn MtpBackend>, id, info }`:
    /// reads go straight to the backend, so a cached one can only serve stale
    /// `info()` (free space), never stale bytes. Invalidated on
    /// `StorageInfoChanged` / `StoreRemoved`, and dropped with the whole entry
    /// on disconnect. Held behind its own `Arc` so a reader can clone the handle
    /// out without re-locking `devices` while it owns the device lock.
    storage_cache: Arc<RwLock<HashMap<u32, Arc<mtp_rs::Storage>>>>,
    /// Test-only tally of `GetStorageInfo` round trips the read paths issued for
    /// this device. Pins the "one storage lookup per device, not per read"
    /// contract that `read_range_direct` exists to hold.
    ///
    /// ❌ `cfg(test)` alone would be wrong: it's set only for a crate's OWN test
    /// target, so counting would silently stop in a consumer's test build.
    #[cfg(any(test, feature = "testing"))]
    storage_lookups: Arc<std::sync::atomic::AtomicUsize>,
    /// Test-only tally of directory listings that went to the wire for this
    /// device (a cache hit doesn't count). Pins "callers queued behind one
    /// listing share it".
    #[cfg(any(test, feature = "testing"))]
    wire_listings: std::sync::atomic::AtomicUsize,
}

/// One process's MTP device sessions, and everything they need from the app.
///
/// A VALUE, not a static: the app builds one at startup and parks it, a test
/// builds one with fakes. Fields are private but accessible from child modules
/// (event_loop, directory_ops, etc.).
pub struct MtpConnectionManager {
    /// Map of device_id -> connected device entry.
    devices: Mutex<HashMap<String, DeviceEntry>>,
    /// Channels to signal event loop shutdown per device.
    event_loop_shutdown: RwLock<HashMap<String, broadcast::Sender<()>>>,
    /// Debouncer for directory change events.
    event_debouncer: EventDebouncer,
    /// What the panes show, which runtime to spawn on, what the index needs to
    /// hear: everything this layer can't answer for itself.
    host: VolumeHost,
    /// Where a device's lifecycle is reported.
    events: Arc<dyn MtpDeviceEvents>,
    /// The storages, by device and id, whose files can be saved back
    /// ([`takes_saves`](Self::takes_saves)). A lock of its own: a volume's capabilities are asked
    /// from sync code, and `devices` may be held across a wait.
    takes_saves: RwLock<HashSet<(String, u32)>>,
    /// How an attached storage becomes a browsable volume.
    registrar: MtpVolumeRegistrar,
    /// Devices whose session-reset recovery is already in flight, so N
    /// operations failing against the same dead session schedule ONE recovery.
    recovering: std::sync::Mutex<HashSet<String>>,
    /// One `connect()` per device at a time, whoever calls it. See `connect_gate.rs`.
    connect_gates: connect_gate::ConnectGates,
    /// Whether MTP support is on, as the user's setting last left it.
    ///
    /// The one bit of product policy this layer holds, and it holds it because
    /// the reopen loop has to read it between attempts: a recovery in flight
    /// must not resurrect a device the user just switched MTP off for. The app
    /// PUSHES the setting in (at startup and on every toggle) and reads it back
    /// for its own auto-connect gate; ❌ this layer never asks the app, which is
    /// what lets it run with no app around it. Starts ON, because a manager that
    /// began by refusing would drop a recovery in the window before that first
    /// push.
    enabled: std::sync::atomic::AtomicBool,
    /// This manager, as background work sees it.
    ///
    /// A `&self` method that has to hand the manager over (to the registrar, to
    /// a spawned task, to an `MtpVolume`) upgrades this. `Weak` rather than a
    /// stored `Arc` because a self-referential `Arc` would keep every retired
    /// manager alive forever; a failed upgrade means the manager is already gone
    /// and the work has nothing left to do, which is a log line and never a
    /// panic.
    self_ref: Weak<Self>,
    /// Test-only: the name a cell has a device report for one of its objects,
    /// keyed by device and handle. The virtual device is backed by a real
    /// folder, which can't hold two same-named files, so a cell makes twins by
    /// having one object answer to another's name (`testing::make_twins`).
    #[cfg(any(test, feature = "testing"))]
    reported_names: RwLock<HashMap<(String, mtp_rs::ObjectHandle), String>>,
}

/// Acquires the device lock with a timeout.
/// This prevents indefinite blocking if the device is unresponsive or another operation is stuck.
async fn acquire_device_lock<'a>(
    device_arc: &'a Arc<Mutex<MtpDevice>>,
    device_id: &str,
    operation: &str,
) -> Result<tokio::sync::MutexGuard<'a, MtpDevice>, MtpConnectionError> {
    wait_for_device_lock(device_arc.lock(), device_id, operation).await
}

/// [`acquire_device_lock`] for a holder that keeps the lock past the call that
/// took it: a read session whose download holds the PTP session between calls
/// (`file_ops.rs`). Same wait, same timeout.
async fn acquire_device_lock_owned(
    device_arc: &Arc<Mutex<MtpDevice>>,
    device_id: &str,
    operation: &str,
) -> Result<tokio::sync::OwnedMutexGuard<MtpDevice>, MtpConnectionError> {
    wait_for_device_lock(Arc::clone(device_arc).lock_owned(), device_id, operation).await
}

/// Waits up to [`DEVICE_LOCK_WAIT_SECS`] for a device-lock acquisition.
async fn wait_for_device_lock<G>(
    lock: impl Future<Output = G>,
    device_id: &str,
    operation: &str,
) -> Result<G, MtpConnectionError> {
    // allowed-dropping-timeout: waiting on a `tokio::Mutex` holds nothing on the wire, so giving up on the wait abandons no transaction.
    tokio::time::timeout(Duration::from_secs(DEVICE_LOCK_WAIT_SECS), lock)
        .await
        .map_err(|_| {
            error!("MTP {}: timed out waiting for device lock", operation);
            MtpConnectionError::Timeout {
                device_id: device_id.to_string(),
            }
        })
}

impl MtpConnectionManager {
    /// Builds a manager over the host it reports to, the sink it reports device
    /// lifecycle into, and the registrar that turns an attached storage into a
    /// volume.
    ///
    /// Comes out in an `Arc` because the manager hands itself to background
    /// tasks and to every `MtpVolume` it causes to exist. Nothing here touches
    /// USB: a manager with no device connected costs three empty maps.
    pub fn new(host: VolumeHost, events: Arc<dyn MtpDeviceEvents>, registrar: MtpVolumeRegistrar) -> Arc<Self> {
        Arc::new_cyclic(|self_ref| Self {
            devices: Mutex::new(HashMap::new()),
            event_loop_shutdown: RwLock::new(HashMap::new()),
            event_debouncer: EventDebouncer::new(Duration::from_millis(EVENT_DEBOUNCE_MS)),
            host,
            events,
            takes_saves: RwLock::default(),
            registrar,
            recovering: std::sync::Mutex::new(HashSet::new()),
            connect_gates: connect_gate::ConnectGates::default(),
            enabled: std::sync::atomic::AtomicBool::new(true),
            self_ref: self_ref.clone(),
            #[cfg(any(test, feature = "testing"))]
            reported_names: RwLock::new(HashMap::new()),
        })
    }

    /// `info` as the device reported it, renamed when a test gave the object
    /// another name (`reported_names`). Every `ObjectInfo` a listing or a
    /// mutation's check reads passes through here; a no-op outside test builds.
    fn as_reported(&self, device_id: &str, info: &mut mtp_rs::ObjectInfo) {
        #[cfg(any(test, feature = "testing"))]
        {
            use cmdr_fs::ignore_poison::RwLockIgnorePoison;
            if let Some(name) = self
                .reported_names
                .read_ignore_poison()
                .get(&(device_id.to_string(), info.handle))
            {
                info.filename = name.clone();
            }
        }
        #[cfg(not(any(test, feature = "testing")))]
        let _ = (device_id, info);
    }

    /// Test-only: from now on the device reports object `handle` as `name`, and
    /// every cached listing of the device is dropped so the next one asks it.
    /// Its one caller, `testing::make_twins`, needs a virtual device too.
    #[cfg(all(feature = "virtual-device", any(test, feature = "testing")))]
    pub(crate) async fn report_object_as_for_test(&self, device_id: &str, handle: mtp_rs::ObjectHandle, name: &str) {
        use cmdr_fs::ignore_poison::RwLockIgnorePoison;
        self.reported_names
            .write_ignore_poison()
            .insert((device_id.to_string(), handle), name.to_string());
        self.clear_listing_caches_for_device(device_id).await;
    }

    /// The seams this layer reaches the app through.
    pub(crate) fn host(&self) -> &VolumeHost {
        &self.host
    }

    /// Whether MTP support is currently on. See [`enabled`](Self::enabled).
    pub fn is_enabled(&self) -> bool {
        self.enabled.load(std::sync::atomic::Ordering::SeqCst)
    }

    /// Turns MTP support on or off, and reports what it WAS.
    ///
    /// The return value is what lets a caller tell a real change from a
    /// redundant push: the app's disable path disconnects every device and
    /// clears its known-device set, and running that for a no-op push would tear
    /// down live sessions.
    pub fn set_enabled(&self, enabled: bool) -> bool {
        self.enabled.swap(enabled, std::sync::atomic::Ordering::SeqCst)
    }

    /// This manager as an owned handle, or `None` once it has been dropped.
    ///
    /// The caller decides what a gone manager means; every current one logs and
    /// returns, because there is no session left for the work to act on.
    fn self_handle(&self) -> Option<Arc<Self>> {
        self.self_ref.upgrade()
    }

    /// Classifies a device error, and starts session recovery when the PTP
    /// session died under it.
    ///
    /// ❗ Every device operation maps its errors through here, ❌ never through
    /// the bare `map_mtp_error`: this is the one choke point that sees a reset
    /// whichever operation tripped it, and a reset nobody schedules a reopen for
    /// leaves the device in the sidebar answering nothing until a replug.
    /// Scheduling is fire-and-forget and deduplicates per device, so the failing
    /// op still returns right away with its own retryable error.
    pub(super) fn map_device_error(&self, e: mtp_rs::Error, device_id: &str) -> MtpConnectionError {
        let mapped = map_mtp_error(e, device_id);
        if matches!(mapped, MtpConnectionError::SessionReset { .. }) {
            self.schedule_recovery(device_id);
        }
        mapped
    }

    /// [`map_device_error`](Self::map_device_error) for an operation that only READS.
    ///
    /// ❗ `mtp_rs::Error::AccessDenied` folds PTP's read-only storage, write-protected
    /// object, and plain denial into one variant, and says nothing about the direction,
    /// so only the call site knows. A write refused this way is the read-only answer; a
    /// read refused this way is the phone keeping a folder (`/Android/data`) private, and
    /// showing that as "read-only" tells someone to find a different destination for a
    /// folder they were only opening.
    pub(super) fn map_device_read_error(&self, e: mtp_rs::Error, device_id: &str, path: &str) -> MtpConnectionError {
        if matches!(e, mtp_rs::Error::AccessDenied) {
            return MtpConnectionError::ReadRefused {
                device_id: device_id.to_string(),
                path: path.to_string(),
            };
        }
        self.map_device_error(e, device_id)
    }

    /// Disconnects from an MTP device.
    ///
    /// Closes the MTP session gracefully. `reason` is forwarded to the
    /// frontend via the `mtp-device-disconnected` event so logs can tell a
    /// user-initiated disconnect apart from a hotplug removal.
    pub async fn disconnect(&self, device_id: &str, reason: MtpDisconnectReason) -> Result<(), MtpConnectionError> {
        info!("Disconnecting from MTP device: {} (reason: {:?})", device_id, reason);

        // Stop the event loop first
        self.stop_event_loop(device_id);

        // Remove from registry
        let entry = {
            let mut devices = self.devices.lock().await;
            devices.remove(device_id)
        };

        let Some(entry) = entry else {
            return Err(MtpConnectionError::NotConnected {
                device_id: device_id.to_string(),
            });
        };

        // Detach this device's volumes
        for storage in &entry.storages {
            self.detach_storage_volume(device_id, storage.id);
        }

        // The device will be closed when it's dropped.
        // MtpDevice::close() takes ownership, but we have it in an Arc<Mutex>.
        // Dropping the entry will drop the Arc, and if this is the last reference,
        // the device will be closed (MtpDevice has a Drop impl that closes the session).
        // We just drop the entry here - the device handle going out of scope handles cleanup.
        drop(entry);

        // Report the device as gone.
        self.events.device_event(MtpDeviceEvent::Disconnected {
            device_id: device_id.to_string(),
            reason,
        });

        info!("MTP device disconnected: {}", device_id);
        Ok(())
    }

    /// Gets information about a connected device.
    pub async fn get_device_info(&self, device_id: &str) -> Option<ConnectedDeviceInfo> {
        let devices = self.devices.lock().await;
        devices.get(device_id).map(|entry| ConnectedDeviceInfo {
            device: entry.info.clone(),
            storages: entry.storages.clone(),
        })
    }

    /// Returns `true` when `device_id` is currently connected, without awaiting.
    ///
    /// Used by `MtpVolume::listing_watch_coverage` (a sync trait method) to gate the
    /// fresh-listing oracle. Uses `try_lock` on the devices map so a hot-path
    /// MTP op holding the mutex doesn't stall pre-flight scan decisions: if the
    /// lock is contended, treat it as "not watched" and fall through to a real
    /// read, which is the safe direction. The oracle re-checks on the next
    /// pre-flight; the lock is held only for short bookkeeping operations on
    /// the device map, so we won't see sustained false negatives.
    pub(crate) fn is_connected(&self, device_id: &str) -> bool {
        match self.devices.try_lock() {
            Ok(guard) => guard.contains_key(device_id),
            Err(_) => false,
        }
    }

    /// Clone the priority gate for a connected device, or `None` if it isn't in
    /// the registry. The gate is cheap to clone (`Arc` inside), so callers hold
    /// the registry lock only briefly here, then use the clone unlocked.
    async fn priority_gate(&self, device_id: &str) -> Option<DevicePriorityGate> {
        let devices = self.devices.lock().await;
        devices.get(device_id).map(|entry| entry.priority_gate.clone())
    }

    /// The shared session handle for a connected device, or `NotConnected`. The
    /// registry lock is held only to clone it out.
    async fn device_arc(&self, device_id: &str) -> Result<Arc<Mutex<MtpDevice>>, MtpConnectionError> {
        let devices = self.devices.lock().await;
        devices
            .get(device_id)
            .map(|entry| Arc::clone(&entry.device))
            .ok_or_else(|| MtpConnectionError::NotConnected {
                device_id: device_id.to_string(),
            })
    }

    /// Take a foreground-priority guard for a device op, so the background scan
    /// yields to it. Returns `None` if the device isn't connected (the op will
    /// fail later with `NotConnected` anyway; running un-guarded is harmless).
    /// Hold the returned guard across the whole foreground device op.
    async fn foreground_guard(&self, device_id: &str) -> Option<ForegroundGuard> {
        Some(self.priority_gate(device_id).await?.foreground_guard())
    }

    /// Background yield point for the index scan: park while any foreground op on
    /// this device is pending, returning once it's clear. Called between scan
    /// units. A no-op (returns immediately) if the device isn't connected or no
    /// foreground op pends, so the scan never stalls on a missing gate.
    pub(crate) async fn background_yield_point(&self, device_id: &str) {
        if let Some(gate) = self.priority_gate(device_id).await {
            gate.background_yield_point().await;
        }
    }

    /// Whether a running transfer reading from this device should stop at its
    /// checkpoint and `background_yield_point`, the way the scan does between
    /// units: a foreground op pends and no read owns the device lock between
    /// calls (`DevicePriorityGate::transfer_should_yield` says why that half
    /// matters).
    ///
    /// The cheap per-chunk probe `CheckpointStream` polls. `false` when the
    /// device isn't connected (no gate ⇒ nothing to yield to), so a transfer
    /// over a vanished device never wedges on a missing gate.
    pub(crate) async fn transfer_should_yield(&self, device_id: &str) -> bool {
        match self.priority_gate(device_id).await {
            Some(gate) => gate.transfer_should_yield(),
            None => false,
        }
    }

    /// Gets information about all connected devices.
    pub async fn get_all_connected_devices(&self) -> Vec<ConnectedDeviceInfo> {
        let devices = self.devices.lock().await;
        devices
            .values()
            .map(|entry| ConnectedDeviceInfo {
                device: entry.info.clone(),
                storages: entry.storages.clone(),
            })
            .collect()
    }

    /// Test-only: the REVERSE (`handle_to_path`) side of the path cache for one
    /// handle. Lets tests assert the bidirectional invariant directly, which is
    /// otherwise invisible: `resolve_handle_to_path` silently falls back to a USB
    /// parent-chain walk when the reverse entry is missing, so a desync looks
    /// like correct behavior until a handle is reused or the object is gone.
    #[cfg(all(test, feature = "virtual-device"))]
    pub(crate) async fn cached_path_for_handle(
        &self,
        device_id: &str,
        storage_id: u32,
        handle: mtp_rs::ObjectHandle,
    ) -> Option<AppPathBuf> {
        let devices = self.devices.lock().await;
        devices
            .get(device_id)?
            .path_cache
            .read()
            .ok()?
            .get(&storage_id)?
            .handle_to_path
            .get(&handle)
            .cloned()
    }

    /// Test-only: the FORWARD (`path_to_handle`) side, for tests that need an
    /// object's handle without re-listing (a re-list would repopulate BOTH
    /// directions and mask exactly the desync under test). `path` is storage path
    /// text, as every session call takes one.
    #[cfg(all(test, feature = "virtual-device"))]
    pub(crate) async fn cached_handle_for_path(
        &self,
        device_id: &str,
        storage_id: u32,
        path: &str,
    ) -> Option<mtp_rs::ObjectHandle> {
        let path = storage_path::storage_path(path)?;
        let devices = self.devices.lock().await;
        devices
            .get(device_id)?
            .path_cache
            .read()
            .ok()?
            .get(&storage_id)?
            .path_to_handle
            .get(&path)
            .copied()
    }

    /// Test-only: points the path cache's `path` at `handle`, the state a device
    /// leaves Cmdr in when it frees a cached object's handle and hands it to
    /// another object (the virtual device never reuses one, so a cell plants it).
    #[cfg(all(test, feature = "virtual-device"))]
    pub(crate) async fn plant_cached_handle(
        &self,
        device_id: &str,
        storage_id: u32,
        path: &str,
        handle: mtp_rs::ObjectHandle,
    ) {
        let path = storage_path::storage_path(path).expect("a storage path");
        let devices = self.devices.lock().await;
        let entry = devices.get(device_id).expect("a connected device");
        entry
            .path_cache
            .write()
            .expect("an unpoisoned path cache")
            .entry(storage_id)
            .or_default()
            .insert(path, handle);
    }

    /// Test-only: how many `GetStorageInfo` round trips the bounded-read path has
    /// issued for this device. See `DeviceEntry::storage_lookups`. Only the
    /// virtual-device tests can assert it, so it carries that gate too.
    #[cfg(all(test, feature = "virtual-device"))]
    pub(crate) async fn storage_lookup_count(&self, device_id: &str) -> usize {
        let devices = self.devices.lock().await;
        devices
            .get(device_id)
            .map(|entry| entry.storage_lookups.load(std::sync::atomic::Ordering::Relaxed))
            .unwrap_or(0)
    }

    /// Test-only: how many directory listings went to the wire for this device.
    /// See `DeviceEntry::wire_listings`.
    #[cfg(all(test, feature = "virtual-device"))]
    pub(crate) async fn wire_listing_count(&self, device_id: &str) -> usize {
        let devices = self.devices.lock().await;
        devices
            .get(device_id)
            .map(|entry| entry.wire_listings.load(std::sync::atomic::Ordering::Relaxed))
            .unwrap_or(0)
    }
}

// Remaining impl blocks are in submodules:
// - directory_ops.rs: list_directory; scan_listing.rs: list_directory_for_scan
// - resolve.rs: resolve_path_to_handle
// - session_reset.rs: handle_device_session_reset, handle_device_disconnected
// - cache.rs: clear_all_listing_caches, invalidate_listing_cache
// - connect.rs: connect; storage_ops.rs: a storage area that comes, goes, or is asked for its space
// - event_loop.rs: start_event_loop, stop_event_loop, event handling
// - file_ops.rs: open_read_session + read_next_window (streamed reads), read_range_direct, upload_from_stream
// - mutation_ops.rs: delete_object, create_folder, rename_object, move_object
// - bulk_ops.rs: scan_for_copy, upload_recursive

/// Generates icon ID for MTP files.
fn get_mtp_icon_id(is_dir: bool, filename: &str) -> String {
    if is_dir {
        return "dir".to_string();
    }
    if let Some(ext) = storage_path::extension_of(filename) {
        return format!("ext:{}", ext.to_lowercase());
    }
    "file".to_string()
}
