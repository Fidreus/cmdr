//! Opening a device, end to end: find it on the bus, open its session, ask what storage it has
//! and whether it takes writes, then register it, attach its volumes, and start its event loop.

use super::errors::MtpConnectionError;
use super::events::MtpDeviceEvent;
use super::scheduler::DevicePriorityGate;
use super::{ConnectedDeviceInfo, DeviceEntry, DeviceWatch, MtpConnectionManager};
use crate::types::{MtpDeviceInfo, MtpStorageInfo};
use cmdr_fs::log_private::LogPrivate;
use log::{debug, error, info, warn};
use mtp_rs::{MtpDevice, MtpDeviceBuilder};
use std::collections::{HashMap, HashSet};
use std::sync::{Arc, RwLock};
use std::time::Duration;
use tokio::sync::Mutex;

/// Per-USB-transfer timeout handed to mtp-rs, the ONE bound that can stop a
/// stuck device without abandoning anything.
///
/// mtp-rs applies it to each bulk transfer and, on expiry, returns
/// `PtpError::Timeout` while LEAVING the transfer pending on the endpoint, so
/// nothing is abandoned mid-transaction. This is the bound Cmdr relies on
/// instead of wrapping calls in `tokio::time::timeout` (which drops the future).
/// 30 s matches mtp-rs's own default; stated here so the choice is deliberate.
const USB_TRANSFER_TIMEOUT_SECS: u64 = 30;

/// Resolve a device id (`mtp-{serial}` or `mtp-{location_id}`) to the live
/// USB `location_id` to open it with.
///
/// The device id is now serial-based when the device reports a serial
/// (`cmdr_fs::volume::mtp_ids`), so it can no longer be NUMERICALLY parsed back into a
/// location_id. Instead we re-enumerate and match the requested id against each
/// live device's computed id — the same derivation discovery uses — and return
/// its location_id. This keeps the id OPAQUE (no substring interpretation) and
/// works for both serial and location ids. `None` if no currently-connected device produces this id.
pub(super) fn resolve_device_location_id(device_id: &str) -> Option<u64> {
    crate::list_mtp_devices()
        .into_iter()
        .find(|d| d.id == device_id)
        .map(|d| d.location_id)
}

/// Opens an MTP device by location_id.
async fn open_device(location_id: u64) -> Result<MtpDevice, mtp_rs::Error> {
    MtpDeviceBuilder::new()
        .timeout(Duration::from_secs(USB_TRANSFER_TIMEOUT_SECS))
        .open_by_location(location_id)
        .await
}

/// Probes whether a storage actually supports writes by attempting to create
/// and delete a hidden test folder.
///
/// Some devices (especially cameras) report ReadWrite capability but actually
/// reject writes at runtime with `StoreReadOnly`. This probe detects such cases early.
///
/// Returns `true` if writes are supported (or probe was inconclusive), `false` only
/// if the device explicitly rejected writes with `StoreReadOnly` or `AccessDenied`.
pub(super) async fn probe_write_capability(storage: &mtp_rs::Storage, storage_name: &str) -> bool {
    const PROBE_FOLDER_NAME: &str = ".cmdr_write_probe";

    // ❌ No wall-clock timeout around the probe. A slow device answering
    // `CreateObject` in 4 s is common; abandoning the transaction at 3 s would
    // wedge the phone at CONNECT time, which is the worst possible moment. The
    // transport bounds each USB transfer on its own, so this stays bounded.
    match storage.create_folder(None, PROBE_FOLDER_NAME).await {
        Ok(handle) => {
            // Success! Clean up by deleting the probe folder
            debug!(
                target: "cmdr_mtp::connection",
                "Storage volumeName={:?}: write probe succeeded, cleaning up",
                LogPrivate::volume(storage_name)
            );
            if let Err(e) = storage.delete(handle).await {
                warn!(
                    target: "cmdr_mtp::connection",
                    "Storage volumeName={:?}: failed to clean up probe folder: {e:?}",
                    LogPrivate::volume(storage_name)
                );
            }
            true
        }
        Err(e) => {
            // A neutral `AccessDenied` (read-only storage or write-protected/denied)
            // means the device truly refuses writes. A stale-handle rejection (can't
            // create at root) is non-fatal: Android often blocks root creation but is
            // still writable into existing folders.
            let is_read_only_error = matches!(e, mtp_rs::Error::AccessDenied);

            if is_read_only_error {
                debug!(
                    target: "cmdr_mtp::connection",
                    "Storage '{}': write probe failed with read-only error: {:?}",
                    LogPrivate::volume(storage_name),
                    e
                );
                false
            } else {
                // Other errors (InvalidObjectHandle, InvalidParentObject, etc.) likely mean
                // we just can't create at root, not that the device is read-only.
                // Android devices often don't allow creating at root but are still writable.
                debug!(
                    target: "cmdr_mtp::connection",
                    "Storage '{}': write probe failed with non-fatal error (assuming writable): {:?}",
                    LogPrivate::volume(storage_name),
                    e
                );
                true
            }
        }
    }
}

/// Gets storage information from a connected device.
///
/// # Arguments
/// * `device` - The connected MTP device
/// * `device_supports_write` - Whether the device supports write operations (SendObjectInfo)
async fn get_storages(device: &MtpDevice, device_supports_write: bool) -> Result<Vec<MtpStorageInfo>, mtp_rs::Error> {
    debug!(target: "cmdr_mtp::connection", "Calling device.storages()...");
    let storage_list = device.storages().await?;
    debug!(target: "cmdr_mtp::connection", "Got {} storage(s)", storage_list.len());
    let mut storages = Vec::new();

    for storage in storage_list {
        let info = storage.info();
        // Check if storage reports read-only capability
        let storage_reports_read_only = !info.is_writable;

        // Determine actual read-only status
        let is_read_only = if !device_supports_write || storage_reports_read_only {
            // Device/storage claims no write support - trust it
            true
        } else {
            // Device claims write support - probe to verify
            // This catches cameras that advertise write support but reject writes at runtime
            let probe_ok = probe_write_capability(&storage, &info.description).await;
            if !probe_ok {
                info!(
                    target: "cmdr_mtp::connection",
                    "Storage '{}' claims write support but probe failed - marking read-only",
                    info.description
                );
            }
            !probe_ok // read-only if probe failed
        };

        // Log final determination
        info!(
            target: "cmdr_mtp::connection",
            "Storage '{}': is_writable={}, device_supports_write={}, is_read_only={}",
            info.description, info.is_writable, device_supports_write, is_read_only
        );

        storages.push(MtpStorageInfo {
            id: storage.id().0 as u32,
            name: info.description.clone(),
            total_bytes: info.total_capacity,
            available_bytes: info.free_space,
            storage_type: Some(format!("{:?}", info.storage_type)),
            is_read_only,
        });
    }

    Ok(storages)
}

impl MtpConnectionManager {
    /// Connects to an MTP device by ID.
    ///
    /// Opens an MTP session and retrieves storage information.
    ///
    /// # Returns
    ///
    /// Information about the connected device including available storages.
    pub async fn connect(
        &self,
        device_id: &str,
        watch: DeviceWatch,
    ) -> Result<ConnectedDeviceInfo, MtpConnectionError> {
        let events = &self.events;
        // ❗ One open per device at a time: the auto-connect retry loop, the user's
        // connect, and the session-reset reopen all land here on their own schedule,
        // and the check below alone is a check-then-act. A caller that waited comes
        // through to the session the first one opened.
        let _slot = self.connect_gates.claim(device_id).await;
        // Check if already connected - if so, return existing connection info (idempotent)
        {
            let devices = self.devices.lock().await;
            if let Some(entry) = devices.get(device_id) {
                debug!(
                    target: "cmdr_mtp::connection",
                    "connect: {} already connected, returning existing connection info",
                    device_id
                );
                return Ok(ConnectedDeviceInfo {
                    device: entry.info.clone(),
                    storages: entry.storages.clone(),
                });
            }
        }

        info!(target: "cmdr_mtp::connection", "Connecting to MTP device: {}", device_id);

        // Resolve device_id (serial- or location-based) to a live USB location_id
        // by matching the live device enumeration. A serial id can't be parsed
        // back into a location, so we look it up rather than decode it.
        let location_id = resolve_device_location_id(device_id).ok_or_else(|| MtpConnectionError::DeviceNotFound {
            device_id: device_id.to_string(),
        })?;
        debug!(target: "cmdr_mtp::connection", "Resolved device_id to location_id={}", location_id);

        // Find and open the device
        debug!(target: "cmdr_mtp::connection", "Opening MTP device...");
        let device = match open_device(location_id).await {
            Ok(d) => d,
            Err(e) => {
                // Check for exclusive access error
                if e.is_exclusive_access() {
                    #[cfg(target_os = "macos")]
                    let blocking_process = super::usb_owner::get_usb_exclusive_owner();
                    #[cfg(any(target_os = "linux", target_os = "windows"))]
                    let blocking_process: Option<String> = None;

                    // Report it so the app can offer the workaround.
                    events.device_event(MtpDeviceEvent::ExclusiveAccess {
                        device_id: device_id.to_string(),
                        blocking_process: blocking_process.clone(),
                    });

                    return Err(MtpConnectionError::ExclusiveAccess {
                        device_id: device_id.to_string(),
                        blocking_process,
                    });
                }

                // Check for permission errors (Linux: missing udev rules).
                //
                // mtp-rs classifies a missing-udev-rules denial (`EACCES`) as the
                // typed `Error::PermissionDenied`, distinct from `ExclusiveAccess`
                // (`EBUSY` / macOS exclusive). Use the typed predicate rather than
                // matching message text.
                #[cfg(target_os = "linux")]
                {
                    if e.is_permission_denied() {
                        events.device_event(MtpDeviceEvent::PermissionDenied {
                            device_id: device_id.to_string(),
                        });
                        return Err(MtpConnectionError::PermissionDenied {
                            device_id: device_id.to_string(),
                        });
                    }
                }

                // Map other errors
                return Err(self.map_device_error(e, device_id));
            }
        };

        // Get device info
        let mtp_info = device.device_info();

        // Speed isn't exposed by the open MTP session — read it from a fresh USB
        // enumeration. `list_devices()` is a cheap syscall (no device open).
        let usb_speed = MtpDevice::list_devices()
            .ok()
            .and_then(|devs| devs.into_iter().find(|d| d.location_id == location_id))
            .and_then(|d| d.speed)
            .and_then(crate::types::usb_speed_from_device);

        let device_info = MtpDeviceInfo {
            id: device_id.to_string(),
            location_id,
            vendor_id: 0, // Not available from device_info
            product_id: 0,
            manufacturer: if mtp_info.manufacturer.is_empty() {
                None
            } else {
                Some(mtp_info.manufacturer.clone())
            },
            product: if mtp_info.model.is_empty() {
                None
            } else {
                Some(mtp_info.model.clone())
            },
            serial_number: if mtp_info.serial_number.is_empty() {
                None
            } else {
                Some(mtp_info.serial_number.clone())
            },
            usb_speed,
        };

        debug!(
            target: "cmdr_mtp::connection",
            "Device opened successfully: {} {}",
            mtp_info.manufacturer, mtp_info.model
        );

        // Check if device supports write operations (upload requires the device to
        // advertise create+send). PTP cameras often don't, making them effectively
        // read-only. The neutral API exposes this via `Capabilities` instead of raw
        // operation codes.
        let caps = device.capabilities();
        let device_supports_write = caps.can_upload;
        info!(
            target: "cmdr_mtp::connection",
            "Device '{}' write support: {} (can_upload={}, can_delete={}, can_rename={})",
            mtp_info.model, device_supports_write, caps.can_upload, caps.can_delete, caps.can_rename
        );

        // Get storage information
        debug!(target: "cmdr_mtp::connection", "Fetching storage information...");
        let storages = match get_storages(&device, device_supports_write).await {
            Ok(s) => s,
            Err(e) => {
                error!(target: "cmdr_mtp::connection", "Failed to get storages for {}: {:?}", device_id, e);
                Vec::new()
            }
        };

        for storage in &storages {
            self.note_saves(device_id, storage, caps);
        }

        let connected_info = ConnectedDeviceInfo {
            device: device_info.clone(),
            storages: storages.clone(),
        };

        // Wrap device in Arc for shared access
        let device_arc = Arc::new(Mutex::new(device));

        // A fresh session forgets the names a test had the last one report: every
        // virtual device gets one device id, and handles restart with each.
        #[cfg(any(test, feature = "testing"))]
        {
            use cmdr_fs::ignore_poison::RwLockIgnorePoison;
            self.reported_names
                .write_ignore_poison()
                .retain(|(id, _), _| id != device_id);
        }

        // Store in registry
        {
            let mut devices = self.devices.lock().await;
            devices.insert(
                device_id.to_string(),
                DeviceEntry {
                    device: Arc::clone(&device_arc),
                    info: device_info,
                    storages,
                    path_cache: RwLock::new(HashMap::new()),
                    listing_cache: RwLock::new(HashMap::new()),
                    short_listings: RwLock::new(HashSet::new()),
                    priority_gate: DevicePriorityGate::default(),
                    storage_cache: Arc::new(RwLock::new(HashMap::new())),
                    #[cfg(any(test, feature = "testing"))]
                    storage_lookups: Arc::new(std::sync::atomic::AtomicUsize::new(0)),
                    #[cfg(any(test, feature = "testing"))]
                    wire_listings: std::sync::atomic::AtomicUsize::new(0),
                },
            );
        }

        // Attach every storage as a browsable volume, so MTP browsing goes
        // through the standard file listing pipeline.
        //
        // ❗ This must finish BEFORE the event loop starts, and it does because
        // `attach_storage_volume` is a plain synchronous call. The loop's
        // consumers (open listings, the per-volume index) route through the
        // volume registry, so an event that beat the volumes into existence
        // would have nothing to land on. See `volume_registrar.rs`.
        for storage in &connected_info.storages {
            self.attach_storage_volume(device_id, storage.id, &storage.name);
        }

        // Start the event loop for file watching.
        if watch == DeviceWatch::Live {
            self.start_event_loop(device_id.to_string(), device_arc);
        }

        // Report the device as up.
        events.device_event(MtpDeviceEvent::Connected {
            device_id: device_id.to_string(),
            device_name: connected_info.device.product.clone().unwrap_or_default(),
            storages: connected_info.storages.clone(),
        });

        // PII-free analytics: an MTP device connected. No device / product / storage
        // identifiers ever cross, which the seam's `&[(&str, &str)]` shape is there
        // to keep true.
        self.host.analytics().record("mtp_connected", &[]);

        info!(
            target: "cmdr_mtp::connection",
            "MTP device connected: {} ({} storages)",
            device_id,
            connected_info.storages.len()
        );

        Ok(connected_info)
    }
}
