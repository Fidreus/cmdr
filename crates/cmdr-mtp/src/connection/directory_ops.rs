//! MTP directory listing for someone waiting on it. The background scan lists through `scan_listing.rs`.

use cmdr_fs::app_path::{AppPath, AppPathBuf, Namer};
use log::{debug, error};
use mtp_rs::{CancelToken, ListingItem, ObjectHandle, StorageId};
use std::sync::Arc;
use std::time::Instant;

use super::cache::{CachedListing, LISTING_CACHE_TTL_SECS};
use super::errors::MtpConnectionError;
use super::storage_path::{self, storage_path_on};
use super::{MtpConnectionManager, acquire_device_lock, convert_mtp_datetime, get_mtp_icon_id, twins};
use cmdr_fs::entry::FileEntry;
use cmdr_fs::ignore_poison::RwLockIgnorePoison;
use cmdr_fs::log_error::LogError;
use cmdr_fs::log_private::LogPrivate;

/// Global counter for generating unique request IDs for debugging.
static REQUEST_COUNTER: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

/// Tracks concurrent list_directory calls for debugging lock contention.
pub(super) static CONCURRENT_LIST_CALLS: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);

/// How often to call the progress callback (every N handles processed).
const PROGRESS_INTERVAL: usize = 20;

/// What every MTP entry answers for `FileEntry::permissions`: the field's
/// documented "this backend has no permission concept" sentinel.
///
/// ❗ PTP/MTP has no mode. An earlier `0o755`/`0o644` here looked harmless as a
/// display value, but the cross-volume copy engine reads a non-zero mode as a
/// FACT about the source and puts it on what it writes
/// (`transfer/volume/landed_mode.rs`), so a plausible-looking guess would widen
/// a landed file under a strict umask on nobody's authority. Say nothing
/// instead.
const NO_PERMISSION_CONCEPT: u32 = 0;

impl MtpConnectionManager {
    /// Lists the contents of a directory on an MTP device.
    ///
    /// # Arguments
    ///
    /// * `device_id` - The connected device ID
    /// * `storage_id` - The storage ID within the device
    /// * `path` - Virtual path to list (for example, "/" or "/DCIM")
    ///
    /// # Returns
    ///
    /// A vector of FileEntry objects suitable for the file browser.
    pub async fn list_directory(
        &self,
        device_id: &str,
        storage_id: u32,
        path: &str,
    ) -> Result<Vec<FileEntry>, MtpConnectionError> {
        self.list_directory_with_cancel(device_id, storage_id, path, None).await
    }

    /// Like [`list_directory`](Self::list_directory) but accepts a cooperative
    /// cancel token. When the token flips, the in-flight per-handle
    /// `GetObjectInfo` loop bails within one USB roundtrip with
    /// `MtpConnectionError::Cancelled`. Use this from MTP write-op paths so
    /// `OperationIntent::Stopped` cuts the wire activity, not just the loop
    /// above it.
    pub async fn list_directory_with_cancel(
        &self,
        device_id: &str,
        storage_id: u32,
        path: &str,
        cancel: Option<&CancelToken>,
    ) -> Result<Vec<FileEntry>, MtpConnectionError> {
        use std::sync::atomic::Ordering;

        // Foreground priority: a user pane listing must preempt the background
        // scan. The guard makes this op count as foreground-pending for its whole
        // lifetime, so the scan yields between units.
        let _fg = self.foreground_guard(device_id).await;

        // Generate unique request ID for tracing this call
        let request_id = REQUEST_COUNTER.fetch_add(1, Ordering::Relaxed);
        let call_start = Instant::now();

        // Track concurrent calls
        let concurrent_before = CONCURRENT_LIST_CALLS.fetch_add(1, Ordering::Relaxed);
        debug!(
            "MTP list_directory [req#{}]: START device={}, storage={}, path={}, concurrent_calls={}",
            request_id,
            device_id,
            storage_id,
            LogPrivate::dir_path(path),
            concurrent_before + 1
        );

        // Wrap the entire operation to ensure we decrement the counter on exit
        let result = self
            .list_directory_inner(request_id, device_id, storage_id, path, call_start, cancel)
            .await;

        let concurrent_after = CONCURRENT_LIST_CALLS.fetch_sub(1, Ordering::Relaxed);
        debug!(
            "MTP list_directory [req#{}]: END total_time={:?}, concurrent_calls_remaining={}",
            request_id,
            call_start.elapsed(),
            concurrent_after - 1
        );

        result
    }

    /// Lists directory contents with a progress callback and an optional
    /// cooperative cancel token.
    ///
    /// Same as `list_directory_with_cancel`, but calls `on_progress(fetched_count)`
    /// periodically during the per-object metadata fetch phase so callers can
    /// report incremental progress to the UI. The token is threaded into the
    /// per-handle stream so a flipped flag aborts the USB roundtrip loop
    /// within one roundtrip's latency.
    ///
    /// This is a separate method (not merged with `list_directory_with_cancel`)
    /// because the `&dyn Fn(usize)` callback is not `Send`, and the non-progress
    /// path must produce a `Send` future for use in Tauri commands and `tokio::spawn`.
    pub(crate) async fn list_directory_with_progress_and_cancel(
        &self,
        device_id: &str,
        storage_id: u32,
        path: &str,
        on_progress: &(dyn Fn(cmdr_fs::volume::ListingProgress) + Sync),
        cancel: Option<&CancelToken>,
    ) -> Result<Vec<FileEntry>, MtpConnectionError> {
        use std::sync::atomic::Ordering;

        // Foreground priority (the progress variant drives interactive pane
        // navigation): preempt the background scan for this op's lifetime.
        let _fg = self.foreground_guard(device_id).await;

        let request_id = REQUEST_COUNTER.fetch_add(1, Ordering::Relaxed);
        let call_start = Instant::now();

        let concurrent_before = CONCURRENT_LIST_CALLS.fetch_add(1, Ordering::Relaxed);
        debug!(
            "MTP list_directory_with_progress [req#{}]: START device={}, storage={}, path={}, concurrent_calls={}",
            request_id,
            device_id,
            storage_id,
            LogPrivate::dir_path(path),
            concurrent_before + 1
        );

        let result = self
            .list_directory_inner_with_progress(
                request_id,
                device_id,
                storage_id,
                path,
                call_start,
                on_progress,
                cancel,
            )
            .await;

        let concurrent_after = CONCURRENT_LIST_CALLS.fetch_sub(1, Ordering::Relaxed);
        debug!(
            "MTP list_directory_with_progress [req#{}]: END total_time={:?}, concurrent_calls_remaining={}",
            request_id,
            call_start.elapsed(),
            concurrent_after - 1
        );

        result
    }

    /// Inner implementation of list_directory with detailed phase logging.
    ///
    /// Uses `storage.list_objects()` which blocks until all objects are fetched.
    /// This produces a `Send` future, which is required by Tauri commands and `tokio::spawn`.
    async fn list_directory_inner(
        &self,
        request_id: u64,
        device_id: &str,
        storage_id: u32,
        path: &str,
        call_start: Instant,
        cancel: Option<&CancelToken>,
    ) -> Result<Vec<FileEntry>, MtpConnectionError> {
        // Normalize the path for building child paths
        let parent_path = storage_path_on(device_id, path)?;

        if let Some(entries) = self
            .fresh_cached_listing(request_id, device_id, storage_id, &parent_path)
            .await
        {
            return Ok(entries);
        }

        // Get the device and resolve path to handle
        let path_resolve_start = Instant::now();
        debug!(
            "MTP list_directory [req#{}]: acquiring devices registry lock...",
            request_id
        );
        debug!("MTP list_directory [req#{}]: resolving path to handle...", request_id);
        let parent_handle = self.resolve_path_to_handle(device_id, storage_id, path).await?;
        debug!(
            "MTP list_directory [req#{}]: resolved to handle {:?} in {:?}",
            request_id,
            parent_handle,
            path_resolve_start.elapsed()
        );
        let device_arc = {
            let devices = self.devices.lock().await;
            debug!(
                "MTP list_directory [req#{}]: got devices registry lock in {:?}, looking up device...",
                request_id,
                path_resolve_start.elapsed()
            );
            let entry = devices.get(device_id).ok_or_else(|| MtpConnectionError::NotConnected {
                device_id: device_id.to_string(),
            })?;
            Arc::clone(&entry.device)
        };
        debug!(
            "MTP list_directory [req#{}]: path resolution complete, total_time={:?}",
            request_id,
            path_resolve_start.elapsed()
        );

        // List directory contents (async operation)
        let device_lock_start = Instant::now();
        debug!(
            "MTP list_directory [req#{}]: waiting to acquire device USB lock...",
            request_id
        );
        let device =
            acquire_device_lock(&device_arc, device_id, &format!("list_directory[req#{}]", request_id)).await?;
        // A listing that finished while this call queued answers it too.
        if let Some(entries) = self
            .fresh_cached_listing(request_id, device_id, storage_id, &parent_path)
            .await
        {
            return Ok(entries);
        }
        let device_lock_acquired_at = Instant::now();
        debug!(
            "MTP list_directory [req#{}]: acquired device USB lock after {:?} wait, getting storage...",
            request_id,
            device_lock_start.elapsed()
        );

        // Get the storage object
        let usb_io_start = Instant::now();
        let storage = device
            .storage(StorageId(u64::from(storage_id)))
            .await
            .map_err(|e| self.map_device_read_error(e, device_id, path))?;
        debug!(
            "MTP list_directory [req#{}]: got storage object in {:?}",
            request_id,
            usb_io_start.elapsed()
        );

        // Use list_objects which returns Vec<ObjectInfo> directly
        let parent_opt = if parent_handle == ObjectHandle::ROOT {
            None
        } else {
            Some(parent_handle)
        };

        let list_objects_start = Instant::now();
        debug!(
            "MTP list_directory [req#{}]: calling list_objects (parent={:?}, cancel={})...",
            request_id,
            parent_opt, // allowed-log-private: an MTP object handle (a number), not a name
            cancel.is_some()
        );
        let collected = match storage.collect_objects_with_cancel(parent_opt, cancel).await {
            Ok(collected) => collected,
            Err(e) => {
                let mapped_err = self.map_device_read_error(e, device_id, path);
                error!(
                    "MTP list_directory [req#{}]: list_objects failed after {:?}: {}",
                    request_id,
                    list_objects_start.elapsed(),
                    LogError(&mapped_err)
                );
                return Err(mapped_err);
            }
        };

        let mut object_infos = collected.objects;
        debug!(
            "MTP list_directory [req#{}]: list_objects returned {} objects in {:?}, total USB I/O time={:?}",
            request_id,
            object_infos.len(),
            list_objects_start.elapsed(),
            usb_io_start.elapsed()
        );

        for info in &mut object_infos {
            self.as_reported(device_id, info);
        }
        let (entries, cache_updates) = convert_object_infos(&parent_path, &object_infos);
        let skipped_objects = collected.skipped.len();

        // Release device lock before updating cache
        drop(storage);
        drop(device);
        let lock_held_duration = device_lock_acquired_at.elapsed();
        debug!(
            "MTP list_directory [req#{}]: released device USB lock after holding for {:?}",
            request_id, lock_held_duration
        );

        let entries = self
            .finalize_listing(
                request_id,
                device_id,
                storage_id,
                parent_path,
                entries,
                cache_updates,
                skipped_objects,
                call_start,
            )
            .await;
        Ok(entries)
    }

    /// Inner implementation with progress callback.
    ///
    /// Uses `list_objects_stream()` to get the handle count upfront, then fetches
    /// metadata per handle with periodic progress callbacks. This gives the UI
    /// incremental feedback during MTP folder navigation.
    ///
    /// Only called from `block_on` (sync Volume trait), so no `Send` requirement.
    #[allow(
        clippy::too_many_arguments,
        reason = "internal helper that mirrors `list_directory_inner` with the extra progress callback; grouping into a struct would obscure the call-trace request_id logging"
    )]
    async fn list_directory_inner_with_progress(
        &self,
        request_id: u64,
        device_id: &str,
        storage_id: u32,
        path: &str,
        call_start: Instant,
        on_progress: &(dyn Fn(cmdr_fs::volume::ListingProgress) + Sync),
        cancel: Option<&CancelToken>,
    ) -> Result<Vec<FileEntry>, MtpConnectionError> {
        let parent_path = storage_path_on(device_id, path)?;

        if let Some(entries) = self
            .fresh_cached_listing(request_id, device_id, storage_id, &parent_path)
            .await
        {
            return Ok(entries);
        }

        let parent_handle = self.resolve_path_to_handle(device_id, storage_id, path).await?;
        let device_arc = {
            let devices = self.devices.lock().await;
            let entry = devices.get(device_id).ok_or_else(|| MtpConnectionError::NotConnected {
                device_id: device_id.to_string(),
            })?;
            Arc::clone(&entry.device)
        };

        // Acquire device USB lock
        let device = acquire_device_lock(
            &device_arc,
            device_id,
            &format!("list_directory_progress[req#{}]", request_id),
        )
        .await?;
        // A listing that finished while this call queued answers it too.
        if let Some(entries) = self
            .fresh_cached_listing(request_id, device_id, storage_id, &parent_path)
            .await
        {
            return Ok(entries);
        }

        // Get storage
        let usb_io_start = Instant::now();
        let storage = device
            .storage(StorageId(u64::from(storage_id)))
            .await
            .map_err(|e| self.map_device_read_error(e, device_id, path))?;

        let parent_opt = if parent_handle == ObjectHandle::ROOT {
            None
        } else {
            Some(parent_handle)
        };

        // Get streaming listing (fast: single USB transaction for GetObjectHandles).
        // The cancel token threads into the per-handle GetObjectInfo loop below.
        let mut listing = storage
            .list_objects_stream_with_cancel(parent_opt, cancel)
            .await
            .map_err(|e| self.map_device_read_error(e, device_id, path))?;

        let total = listing.total();
        debug!(
            "MTP list_directory_with_progress [req#{}]: got {} handles in {:?}",
            request_id,
            total,
            usb_io_start.elapsed()
        );

        // Fetch metadata per handle with progress reporting
        let metadata_start = Instant::now();
        let mut entries = Vec::with_capacity(total);
        let mut cache_updates: Vec<(AppPathBuf, ObjectHandle)> = Vec::new();
        let mut skipped_objects = 0;
        // Running tally for the progress callback. Tracked separately from
        // `entries.len()` so dirs / file-bytes / file-count are all available
        // to the FE mid-stream (the Volume trait progress callback takes a
        // `ListingProgress` carrying all three).
        let mut tally = cmdr_fs::volume::ListingProgress::default();

        while let Some(result) = listing.next().await {
            let mut info = match result {
                Ok(ListingItem::Object(info)) => info,
                Ok(ListingItem::Skipped(skipped)) => {
                    skipped_objects += 1;
                    // The device listed this handle and then wouldn't describe it.
                    // mtp-rs decides what's safe to skip (see
                    // `Storage::collect_objects`), so we no longer guess.
                    debug!(
                        "MTP list_directory_with_progress [req#{}]: handle {} unreadable: {}",
                        request_id,
                        skipped.handle.0,
                        // allowed-log-private: mtp-rs's per-handle protocol error, which names no path
                        skipped.error
                    );
                    continue;
                }
                Err(e) => {
                    // Now genuinely fatal. This arm used to `continue` on ANY
                    // error, so a transport or session failure mid-listing quietly
                    // produced a SHORT folder that looked complete. mtp-rs 0.30
                    // separates the two cases, so this can propagate again.
                    return Err(self.map_device_read_error(e, device_id, path));
                }
            };

            self.as_reported(device_id, &mut info);
            let Some((entry, cache_update)) = entry_for_object(&parent_path, &info) else {
                continue;
            };
            let is_dir = entry.is_directory;
            entries.push(entry);
            cache_updates.push(cache_update);

            if is_dir {
                tally.dirs += 1;
            } else {
                tally.files += 1;
                tally.bytes += info.size;
            }

            // Report progress periodically
            let fetched = listing.fetched();
            if fetched % PROGRESS_INTERVAL == 0 || fetched == total {
                on_progress(tally);
            }
        }

        debug!(
            "MTP list_directory_with_progress [req#{}]: fetched {} objects ({} after filtering) in {:?}, USB I/O={:?}",
            request_id,
            total,
            entries.len(),
            metadata_start.elapsed(),
            usb_io_start.elapsed()
        );

        // Release device lock before cache updates
        drop(storage);
        drop(device);

        let entries = self
            .finalize_listing(
                request_id,
                device_id,
                storage_id,
                parent_path,
                entries,
                cache_updates,
                skipped_objects,
                call_start,
            )
            .await;
        Ok(entries)
    }

    /// The cached listing of `dir`, if it's younger than the listing TTL.
    ///
    /// A foreground listing asks twice: on the way in, and again once it holds
    /// the device lock. Callers of one folder queue on that lock, and each one
    /// that checked the cache before an identical listing finished would
    /// otherwise re-list the folder in turn. On MTP a stat lists the parent, so a
    /// conflict check over 101 selected photos queued sixteen 818-entry listings
    /// of `/DCIM/Camera` at 4–9 s apiece, and the copy's first read waited behind
    /// all of them (ERR-44S2Q).
    async fn fresh_cached_listing(
        &self,
        request_id: u64,
        device_id: &str,
        storage_id: u32,
        dir: &AppPath,
    ) -> Option<Vec<FileEntry>> {
        let devices = self.devices.lock().await;
        let cache_map = devices.get(device_id)?.listing_cache.read_ignore_poison();
        let Some(cached) = cache_map
            .get(&storage_id)
            .and_then(|storage_cache| storage_cache.listings.get(dir))
        else {
            debug!(
                "MTP list_directory [req#{request_id}]: cache MISS for path={}",
                LogPrivate::dir_path(dir)
            );
            return None;
        };
        let age_secs = cached.cached_at.elapsed().as_secs();
        if age_secs >= LISTING_CACHE_TTL_SECS {
            debug!(
                "MTP list_directory [req#{request_id}]: cache STALE (age={age_secs}s, TTL={LISTING_CACHE_TTL_SECS}s)"
            );
            return None;
        }
        debug!(
            "MTP list_directory [req#{request_id}]: cache HIT, returning {} entries",
            cached.entries.len()
        );
        Some(cached.entries.clone())
    }

    /// Update caches and sort entries after listing completes.
    #[allow(
        clippy::too_many_arguments,
        reason = "internal helper, grouping into a struct would add complexity"
    )]
    pub(super) async fn finalize_listing(
        &self,
        request_id: u64,
        device_id: &str,
        storage_id: u32,
        parent_path: AppPathBuf,
        mut entries: Vec<FileEntry>,
        mut cache_updates: Vec<(AppPathBuf, ObjectHandle)>,
        skipped_objects: usize,
        call_start: Instant,
    ) -> Vec<FileEntry> {
        // Same-named siblings get a row path each, so every op on a row reaches
        // that row's object (`twins.rs`).
        twins::give_twins_their_own_paths(&parent_path, &mut entries, &mut cache_updates);

        // Update path cache
        let cache_update_start = Instant::now();
        #[cfg(any(test, feature = "testing"))]
        if let Some(entry) = self.devices.lock().await.get(device_id) {
            entry.wire_listings.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        }
        {
            let devices = self.devices.lock().await;
            if let Some(entry) = devices.get(device_id)
                && let Ok(mut cache_map) = entry.path_cache.write()
            {
                cache_map
                    .entry(storage_id)
                    .or_default()
                    .record_listing(&parent_path, cache_updates);
            }
        }

        // Sort: directories first, then files, both alphabetically
        entries.sort_by(|a, b| match (a.is_directory, b.is_directory) {
            (true, false) => std::cmp::Ordering::Less,
            (false, true) => std::cmp::Ordering::Greater,
            _ => a.name.wire().to_lowercase().cmp(&b.name.wire().to_lowercase()),
        });

        // Store in listing cache
        {
            let devices = self.devices.lock().await;
            if let Some(entry) = devices.get(device_id) {
                let mut short = entry.short_listings.write_ignore_poison();
                let folder = (storage_id, parent_path.clone());
                match skipped_objects {
                    0 => short.remove(&folder),
                    _ => short.insert(folder),
                };
            }
            if let Some(entry) = devices.get(device_id)
                && let Ok(mut cache_map) = entry.listing_cache.write()
            {
                let storage_cache = cache_map.entry(storage_id).or_default();
                storage_cache.listings.insert(
                    parent_path,
                    CachedListing {
                        entries: entries.clone(),
                        cached_at: Instant::now(),
                    },
                );
            }
        }
        debug!(
            "MTP list_directory [req#{}]: cache update complete in {:?}",
            request_id,
            cache_update_start.elapsed()
        );

        debug!(
            "MTP list_directory [req#{}]: returning {} entries, total_time={:?}",
            request_id,
            entries.len(),
            call_start.elapsed()
        );

        entries
    }

    /// Whether some folder of `storage_id` was last listed without an object the device names and
    /// won't describe (`ListingItem::Skipped`): its rows aren't all it holds, and nobody knows the
    /// name of the rest. True as well for a device that's gone, which can't say.
    pub(crate) async fn lists_short(&self, device_id: &str, storage_id: u32) -> bool {
        let devices = self.devices.lock().await;
        devices.get(device_id).is_none_or(|entry| {
            let short = entry.short_listings.read_ignore_poison();
            short.iter().any(|(storage, _)| *storage == storage_id)
        })
    }
}

/// One listed object as the pane sees it, plus the path-cache update that lets a
/// later op resolve it: the one place every listing path builds its rows.
///
/// `None` for an object whose name isn't one plain name (empty, `.`, `..`, holding `/`
/// or a NUL): its row's path would name the folder itself, its parent, or another
/// object, so a delete of it would act on something nobody picked. Logged, and left
/// out.
pub(super) fn entry_for_object(
    parent_path: &AppPath,
    info: &mtp_rs::ObjectInfo,
) -> Option<(FileEntry, (AppPathBuf, ObjectHandle))> {
    let is_dir = info.is_folder();
    let Some(child_path) = storage_path::child(parent_path, &info.filename) else {
        debug!(
            "MTP listing: {} lists an object named {} that no path can address, left out",
            LogPrivate::dir_path(parent_path),
            LogPrivate::name(&info.filename)
        );
        return None;
    };
    // The row spells the device's text through MTP's own alphabet, UTF-16 units (#1310).
    let row = FileEntry::native_or_skipped(&info.filename, &child_path.wire(), Namer::Units, is_dir, false)?;
    let entry = FileEntry {
        size: if is_dir { None } else { Some(info.size) },
        modified_at: info.modified.and_then(convert_mtp_datetime),
        created_at: info.created.and_then(convert_mtp_datetime),
        permissions: NO_PERMISSION_CONCEPT,
        icon_id: get_mtp_icon_id(is_dir, &info.filename),
        // Carry the PTP object handle in `inode` so the index can store it per
        // entry; `ObjectRemoved{handle}` then resolves via `find_entry_by_inode`
        // even though the object is already gone.
        inode: Some(info.handle.0),
        ..row
    };
    Some((entry, (child_path, info.handle)))
}

/// Converts a list of `ObjectInfo` into `FileEntry` values and path-to-handle cache updates.
fn convert_object_infos(
    parent_path: &AppPath,
    object_infos: &[mtp_rs::ObjectInfo],
) -> (Vec<FileEntry>, Vec<(AppPathBuf, ObjectHandle)>) {
    let mut entries = Vec::with_capacity(object_infos.len());
    let mut cache_updates = Vec::with_capacity(object_infos.len());

    for info in object_infos {
        if let Some((entry, cache_update)) = entry_for_object(parent_path, info) {
            entries.push(entry);
            cache_updates.push(cache_update);
        }
    }

    (entries, cache_updates)
}
