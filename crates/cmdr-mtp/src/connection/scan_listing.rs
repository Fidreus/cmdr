//! The background scan's own way to list a folder: in small units, each under its own hold of
//! the device lock, parking while the person waits on something. Foreground listings
//! (`directory_ops.rs`) deliberately don't take this path.

use super::directory_ops::entry_for_object;
use super::errors::MtpConnectionError;
use super::storage_path::storage_path_on;
use super::{MtpConnectionManager, acquire_device_lock};
use cmdr_fs::app_path::AppPathBuf;
use cmdr_fs::entry::FileEntry;
use cmdr_fs::volume::ScanListingClock;
use log::debug;
use mtp_rs::{CancelToken, ListingItem, ObjectHandle, StorageId};
use std::sync::Arc;
use std::time::Instant;

/// How many `GetObjectInfo` round trips the background scan does per device-lock
/// hold (one scan "unit"). Between units the scan releases the lock and yields to
/// any pending foreground op, so the worst-case foreground wait is one unit. A
/// single `GetObjectInfo` is single-digit-to-low-tens of ms over USB, so 32 keeps
/// a unit well under ~1 s while keeping lock-acquire overhead negligible against
/// the round trips. Retune here if the foreground latency target changes.
const SCAN_METADATA_BATCH: usize = 32;

/// The `Cancelled` error a scan unit returns when its cancel flag is set at a
/// unit boundary. Matches the wording-free typed classification the write-op
/// layer keys on (`MtpConnectionError::Cancelled`).
fn scan_cancelled(device_id: &str) -> MtpConnectionError {
    MtpConnectionError::Cancelled {
        device_id: device_id.to_string(),
        message: "scan cancelled".to_string(),
    }
}

impl MtpConnectionManager {
    /// List a directory for the BACKGROUND index scan, never holding the device
    /// across the whole folder.
    ///
    /// This is the foreground-priority counterpart to `list_directory*`: instead
    /// of one lock hold spanning `GetObjectHandles` + every `GetObjectInfo`
    /// (which on a 9,000-file folder pins the device for ~30 s and starves
    /// foreground ops), it splits the folder into bounded UNITS and yields to any
    /// pending foreground op between them:
    ///
    /// - **Unit 0**: yield → lock → `list_objects_stream_with_cancel` (one
    ///   `GetObjectHandles`) → release. The `ObjectListing` owns its own
    ///   `Arc<MtpDeviceInner>`, so it survives across lock release/re-acquire.
    /// - **Units 1..n**: yield → lock → up to [`SCAN_METADATA_BATCH`]
    ///   `listing.next()` calls (each one `GetObjectInfo`) → release.
    ///
    /// The yield (`background_yield_point`) parks while a foreground op is
    /// pending, so the scan auto-pauses while the user is active and resumes when
    /// idle. The `cancel` flag is threaded into the `mtp-rs` stream (per-handle
    /// bail) AND checked at every unit boundary, so a scan cancel stops within one
    /// round trip. It populates the same path/listing caches as `list_directory`
    /// via `finalize_listing`.
    ///
    /// `clock` is the walk's wedge timer: it stops while this listing parks at a
    /// yield point or waits for the device lock (held by a foreground op or by
    /// the walk's own sibling listings), and runs during every PTP transaction,
    /// so only a round trip the phone doesn't answer can time the listing out.
    ///
    /// Foreground listings deliberately do NOT use this path: the user wants the
    /// whole listing now, and a foreground listing isn't the thing being starved.
    pub async fn list_directory_for_scan(
        &self,
        device_id: &str,
        storage_id: u32,
        path: &str,
        cancel: Option<&CancelToken>,
        clock: &ScanListingClock,
    ) -> Result<Vec<FileEntry>, MtpConnectionError> {
        let parent_path = storage_path_on(device_id, path)?;

        // The scan walks top-down, so each dir was listed via its parent first
        // and resolves from the cache; a miss means it went away mid-walk.
        let parent_handle = self.resolve_path_to_handle(device_id, storage_id, path).await?;
        let device_arc = {
            let devices = self.devices.lock().await;
            let entry = devices.get(device_id).ok_or_else(|| MtpConnectionError::NotConnected {
                device_id: device_id.to_string(),
            })?;
            Arc::clone(&entry.device)
        };

        let parent_opt = if parent_handle == ObjectHandle::ROOT {
            None
        } else {
            Some(parent_handle)
        };

        // Unit 0: get the handle list (one GetObjectHandles), holding the lock
        // only for that single transaction.
        clock.paused(self.background_yield_point(device_id)).await;
        if cancel.is_some_and(CancelToken::is_cancelled) {
            return Err(scan_cancelled(device_id));
        }
        let mut listing = {
            let device = clock
                .paused(acquire_device_lock(
                    &device_arc,
                    device_id,
                    "list_directory_for_scan[handles]",
                ))
                .await?;
            let storage = device
                .storage(StorageId(u64::from(storage_id)))
                .await
                .map_err(|e| self.map_device_read_error(e, device_id, path))?;

            storage
                .list_objects_stream_with_cancel(parent_opt, cancel)
                .await
                .map_err(|e| self.map_device_read_error(e, device_id, path))?
            // `device` / `storage` drop here, releasing the lock before the
            // metadata batches below.
        };

        let total = listing.total();
        let mut entries = Vec::with_capacity(total);
        let mut cache_updates: Vec<(AppPathBuf, ObjectHandle)> = Vec::new();
        let mut skipped_objects = 0;

        // Units 1..n: fetch metadata in bounded batches, releasing the lock and
        // yielding to foreground between each.
        loop {
            clock.paused(self.background_yield_point(device_id)).await;
            if cancel.is_some_and(CancelToken::is_cancelled) {
                return Err(scan_cancelled(device_id));
            }

            let device = clock
                .paused(acquire_device_lock(
                    &device_arc,
                    device_id,
                    "list_directory_for_scan[meta]",
                ))
                .await?;
            let mut done = false;
            for _ in 0..SCAN_METADATA_BATCH {
                match listing.next().await {
                    Some(Ok(ListingItem::Object(mut info))) => {
                        self.as_reported(device_id, &mut info);
                        if let Some((entry, cache_update)) = entry_for_object(&parent_path, &info) {
                            entries.push(entry);
                            cache_updates.push(cache_update);
                        }
                    }
                    Some(Ok(ListingItem::Skipped(skipped))) => {
                        skipped_objects += 1;
                        // The device listed this handle and then wouldn't describe
                        // it. mtp-rs decides what's safe to skip (see
                        // `Storage::collect_objects`), so we no longer guess: a
                        // single unreadable object doesn't abort the folder.
                        debug!(
                            target: "cmdr_mtp::connection::directory_ops",
                            "list_directory_for_scan: {device_id}:{storage_id} handle {} unreadable: {}",
                            skipped.handle.0,
                            // allowed-log-private: mtp-rs's per-handle protocol error, which names no path
                            skipped.error
                        );
                    }
                    Some(Err(e)) => {
                        // Now genuinely fatal. This arm used to swallow everything
                        // except Cancelled and keep walking, so a transport or
                        // session failure mid-listing quietly produced a SHORT
                        // folder that looked complete. mtp-rs 0.30 separates the
                        // two cases, so this can propagate again.
                        return Err(self.map_device_read_error(e, device_id, path));
                    }
                    None => {
                        done = true;
                        break;
                    }
                }
            }
            drop(device);
            if done {
                break;
            }
        }

        let entries = self
            .finalize_listing(
                u64::MAX, // scan path: a sentinel request id (not traced per-call)
                device_id,
                storage_id,
                parent_path,
                entries,
                cache_updates,
                skipped_objects,
                Instant::now(),
            )
            .await;
        Ok(entries)
    }
}
