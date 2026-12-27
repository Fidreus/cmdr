//! File system watcher with debouncing, incremental processing, and diff computation.
//!
//! Watches directories for changes and hands what it hears to the listing engine,
//! which patches the cache and publishes `directory-diff`s. Two processing paths:
//! incremental (stat each event's path, then `Listings::observe_children`) and
//! full re-read (`Listings::refresh`), the fallback for over 500 changes, a
//! `ListingChange::Rescan` (the OS lost history), or a watch root that changed identity.
//!
//! The OS half is per platform: `watcher/fsevents.rs` (macOS, our `cmdr-fsevent-stream`
//! fork, which passes lost-history signals anchored above the folder through) and
//! `watcher/notify_stream.rs` (elsewhere: `notify`'s inotify on Linux, its
//! `ReadDirectoryChangesW` on Windows). Both speak `ListingChange`.

use super::listing_side::ListingSide;
use cmdr_fs::entry::FileEntry;
#[cfg(any(test, feature = "testing"))]
use cmdr_fs::ignore_poison::IgnorePoison;
use cmdr_fs::ignore_poison::RwLockIgnorePoison;
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

use cmdr_fs::app_path::AppPath;
use std::sync::{Arc, Mutex, RwLock};
use std::time::{Duration, SystemTime};

use cmdr_fs::firmlinks;
use cmdr_fs::log_private::LogPrivate;
use cmdr_fs::volume::WatchCoverage;
use cmdr_listing::ListingId;
use cmdr_listing::host::{ListingObserver, OpenedListing};
use cmdr_listing::{Listings, RefreshOutcome};
use cmdr_local::reading::{get_single_entry, list_directory_core};

#[cfg(target_os = "macos")]
mod fsevents;
#[cfg(not(target_os = "macos"))]
mod notify_stream;
mod release;
#[cfg(target_os = "macos")]
pub(super) use fsevents::WatchRoot;
#[cfg(all(test, target_os = "macos"))]
pub(super) use fsevents::{classify, pump};
#[cfg(all(test, not(target_os = "macos")))]
pub(super) use notify_stream::translate;

/// What one OS event means for a listing, whichever backend heard it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum ListingChange {
    /// Something was created, removed, or renamed at this path (the root or a child).
    Structural(PathBuf),
    /// This path's content or metadata changed.
    Content(PathBuf),
    /// The OS lost history the listing depends on (dropped events, a must-scan anchored
    /// at or above the root, a channel overflow, a watcher error): re-read the listing.
    Rescan,
}

/// Over this many changes in one batch, re-reading the folder beats classifying each.
const FULL_REREAD_THRESHOLD: usize = 500;

/// Default debounce duration in milliseconds (used if not configured)
const DEFAULT_DEBOUNCE_MS: u64 = 200;

/// Configured debounce duration in milliseconds (set by frontend via update_debounce_ms)
static DEBOUNCE_MS: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(DEFAULT_DEBOUNCE_MS);

/// Updates the file watcher debounce duration.
/// This affects newly started watchers; existing watchers keep their original duration.
pub fn update_debounce_ms(ms: u64) {
    DEBOUNCE_MS.store(ms, std::sync::atomic::Ordering::Relaxed);
    log::debug!(target: "cmdr_lib::file_system::watcher", "File watcher debounce updated to {} ms", ms);
}

/// Gets the current debounce duration in milliseconds.
fn get_debounce_ms() -> u64 {
    DEBOUNCE_MS.load(std::sync::atomic::Ordering::Relaxed)
}

/// One OS backend's live watch on a folder (`fsevents.rs`, `notify_stream.rs`), which
/// disarms when dropped.
trait OsWatch: Send + Sync {
    /// Whether its open handle on the folder stops every folder above it from being renamed
    /// (`ReadDirectoryChangesW`'s does; FSEvents and inotify hold none). Such a watch lets go
    /// for Cmdr's own writes there (`watcher/release.rs`).
    fn pins_ancestors(&self) -> bool;

    /// Stops watching, returning once the OS has let go of the folder.
    fn close_now(self: Box<Self>);
}

/// What keeps a watch delivering: the OS stream, which disarms when dropped.
enum WatchStream {
    Os(Box<dyn OsWatch>),
    /// A test build's watch: the bookkeeping without an OS stream, so a test that only
    /// asserts arming, disarming, or coverage never waits on `fseventsd`. Its drop is
    /// free, so `stop_watching`'s lock-free teardown holds trivially.
    #[cfg(any(test, feature = "testing"))]
    Scripted,
    /// Let go for Cmdr's own write at or above the folder (`watcher/release.rs`): no OS
    /// stream until the writes there go quiet and the watch re-arms.
    Released,
}

/// State for a watched directory.
/// NOTE: No `entries` field - we use the unified the listing cache instead.
struct WatchedDirectory {
    #[allow(
        dead_code,
        reason = "held to keep the stream alive; read only by the test-build `has_os_stream`"
    )]
    stream: WatchStream,
    /// What this particular watch observes, decided once when it was armed.
    ///
    /// Resolved here rather than in `Volume::listing_watch_coverage` because the
    /// answer needs a `statfs` on the path, and the oracle that asks for it runs
    /// inside sync recursive scan walkers, once per directory. Deciding at arm
    /// time costs one syscall per open listing, on a path whose `read_dir` has
    /// just succeeded, and leaves the read side a pure in-memory lookup.
    ///
    /// Private on purpose: `coverage_for_listings` is the only reader, so the
    /// backend asks a function rather than reaching into the manager's map.
    coverage: WatchCoverage,
    /// The folder, as the listing passed it in: what `release.rs` matches a write against
    /// and re-arms on.
    path: PathBuf,
    /// The release this watch is waiting out, `None` while it's armed. A later release
    /// bumps it, so only the last one's quiet timer re-arms.
    released: Option<u64>,
}

/// The change watches on the open listings. Cheap to clone; every clone is the same watches.
#[derive(Clone)]
pub struct ListingWatches(Arc<Inner>);

struct Inner {
    side: Arc<dyn ListingSide>,
    /// NOTE: No entries here: the listing cache holds them.
    watches: RwLock<HashMap<ListingId, WatchedDirectory>>,
    /// Drives held for a removal or lock query, in the listing spelling: nothing under one re-arms
    /// (a write's quiet timer included) until [`ListingWatches::take_back_drive`].
    held_drives: Mutex<Vec<PathBuf>>,
    /// Listing ids whose watch arms a real OS stream in a test build.
    #[cfg(any(test, feature = "testing"))]
    real_streams: Mutex<HashSet<ListingId>>,
}

impl ListingWatches {
    /// No watch yet, over what `side` answers.
    pub fn new(side: Arc<dyn ListingSide>) -> Self {
        Self(Arc::new(Inner {
            side,
            watches: RwLock::default(),
            held_drives: Mutex::default(),
            #[cfg(any(test, feature = "testing"))]
            real_streams: Mutex::default(),
        }))
    }

    /// Whether `listing_id` has a watch, armed or let go for a write.
    #[cfg(any(test, feature = "testing"))]
    pub fn is_watching(&self, listing_id: &ListingId) -> bool {
        self.0.watches.read_ignore_poison().contains_key(listing_id)
    }

    /// Start watching a directory for a given listing.
    ///
    /// # Arguments
    /// * `listing_id` - The listing ID from list_directory_start
    /// * `path` - The directory path to watch
    ///
    /// Note: Initial entries are read from the listing cache when needed.
    pub fn start_watching(&self, listing_id: &ListingId, path: &Path) -> Result<(), String> {
        log::debug!(target: "cmdr_lib::file_system::watcher",
            "start_watching: listing_id={}, path={}",
            listing_id,
            LogPrivate::dir_path(path)
        );
        let stream = self.arm_stream(listing_id, path)?;

        // Store in manager (no entries - we use the listing cache)
        let coverage = coverage_for_watched_path(path);
        let mut manager = self.0.watches.write().map_err(|_| "Failed to acquire watcher lock")?;

        manager.insert(
            listing_id.clone(),
            WatchedDirectory {
                stream,
                coverage,
                path: path.to_path_buf(),
                released: None,
            },
        );

        Ok(())
    }

    /// The OS half of an arm. A test build arms `WatchStream::Scripted` unless the
    /// listing opted in with `watch_for_real`; it still refuses a path the OS would.
    /// (Plain backticks: both are test-build-only, so rustdoc can't resolve a link.)
    fn arm_stream(&self, listing_id: &ListingId, path: &Path) -> Result<WatchStream, String> {
        #[cfg(any(test, feature = "testing"))]
        if !self.0.real_streams.lock_ignore_poison().contains(listing_id) {
            return if path.exists() {
                Ok(WatchStream::Scripted)
            } else {
                Err(format!("Failed to watch path: {} doesn't exist", path.display()))
            };
        }
        self.arm_os_stream(listing_id, path)
    }

    /// Makes `listing_id`'s watch arm a real OS stream in this test build. Only for a test
    /// that blocks on the OS delivering an event; keyed by listing id, not a global switch,
    /// so it holds under plain `cargo test`, where every test shares one process.
    #[cfg(test)]
    #[cfg_attr(
        not(target_os = "macos"),
        allow(
            dead_code,
            reason = "its callers, the replaced-root and rename-above cells, are FSEvents- and Windows-only"
        )
    )]
    pub(crate) fn watch_for_real(&self, listing_id: &ListingId) {
        self.0.real_streams.lock_ignore_poison().insert(listing_id.clone());
    }

    /// The release `listing_id`'s watch is waiting out, if any.
    #[cfg(test)]
    pub(crate) fn watched_release(&self, listing_id: &ListingId) -> Option<u64> {
        self.0
            .watches
            .read_ignore_poison()
            .get(listing_id)
            .and_then(|w| w.released)
    }

    /// Whether `listing_id`'s watch holds an OS stream.
    #[cfg(test)]
    pub(crate) fn has_os_stream(&self, listing_id: &ListingId) -> bool {
        matches!(
            self.0.watches.read_ignore_poison().get(listing_id).map(|w| &w.stream),
            Some(WatchStream::Os(_))
        )
    }

    /// The OS stream on `path`, handing each debounced batch to the listing: FSEvents on
    /// macOS (`watcher/fsevents.rs`), `notify` elsewhere (`watcher/notify_stream.rs`).
    fn arm_os_stream(&self, listing_id: &ListingId, path: &Path) -> Result<WatchStream, String> {
        let (watches, id) = (self.clone(), listing_id.clone());
        let deliver = move |changes: Vec<ListingChange>| watches.handle_directory_change_incremental(&id, changes);
        let debounce = Duration::from_millis(get_debounce_ms());
        #[cfg(target_os = "macos")]
        return fsevents::arm(&self.0.side.host().runtime(), WatchRoot::new(path), debounce, deliver)
            .map(|s| WatchStream::Os(Box::new(s)));
        #[cfg(not(target_os = "macos"))]
        return notify_stream::arm(self, path, debounce, deliver, listing_id).map(|s| WatchStream::Os(Box::new(s)));
    }
}

/// What an OS watch on `path` can actually see.
///
/// A network mount answers [`WatchCoverage::ThisMachineOnly`]: FSEvents is a
/// local-VFS notifier, so it reports this machine's writes through the mount and
/// nothing another client does to the share. The pane still updates from the
/// user's own work, which is why the watch is worth arming at all; the oracle
/// just can't treat that cache as a substitute for reading the directory.
///
/// On Windows the probe is `GetDriveTypeW` (`filesystem_kind.rs`): a fixed drive, or a
/// `subst` letter over one, is `EveryWriter`, since every writer goes through this machine's
/// filesystem driver, which is what `ReadDirectoryChangesW` hears (verified for NTFS). A
/// removable drive is `ThisMachineOnly` until someone verifies FAT32 and exFAT's change
/// notifications on one: an unverified claim never lets a delete walk skip a read. A mapped
/// drive or UNC share is `ThisMachineOnly`: the server forwards other clients' changes only
/// if it implements SMB change notify (a Windows server does, verified over
/// `\\localhost\C$`; a NAS may not). Asked of the OS path, so a folder past `MAX_PATH`
/// still probes. Evidence: `crates/cmdr-drives/src/watcher/DETAILS.md` § "Windows listing watches".
fn coverage_for_watched_path(path: &Path) -> WatchCoverage {
    use cmdr_local::filesystem_kind::{is_network, probe_mount_for_path};
    let os_path = cmdr_local::reading::watch_os_path(path).unwrap_or_else(|_| path.to_path_buf());
    let probe = probe_mount_for_path(&os_path);
    if is_network(&probe) || probe.on_removable_drive {
        WatchCoverage::ThisMachineOnly
    } else {
        WatchCoverage::EveryWriter
    }
}

impl ListingWatches {
    /// The coverage recorded for any live watch on `listing_ids`, best answer first.
    ///
    /// Backs `LocalPosixVolume::listing_watch_coverage` (through `AppListings`), so
    /// it must stay a pure in-memory read: it runs once per directory inside
    /// recursive scan walkers.
    pub fn coverage_for_listings(&self, listing_ids: &[ListingId]) -> WatchCoverage {
        let manager = self.0.watches.read_ignore_poison();
        let mut best = WatchCoverage::None;
        for id in listing_ids {
            match manager.get(id).map(|w| w.coverage) {
                // Nothing beats full coverage, so stop at the first one.
                Some(WatchCoverage::EveryWriter) => return WatchCoverage::EveryWriter,
                Some(WatchCoverage::ThisMachineOnly) => best = WatchCoverage::ThisMachineOnly,
                Some(WatchCoverage::None) | None => {}
            }
        }
        best
    }

    /// Arms the listing watcher without making the caller wait for it.
    ///
    /// ❌ Don't call [`Self::start_watching`] from the listing pipeline instead. Arming is slow
    /// and, worse, slow by an amount that has nothing to do with the directory being
    /// listed: it waits on an `FSEventStreamStart` handshake with `fseventsd`, on a
    /// CFRunLoop thread bootstrap, and on [`Self::stop_watching`] finishing the PREVIOUS
    /// listing's teardown. The pipeline arms the watch before it emits `listing-complete`
    /// and the pane renders nothing until that event, so every one of those waits used to
    /// be dead time the user saw as a stalled "Sorting your files, preparing view…"
    /// (measured p50 88 ms, p90 653 ms, max 1.5 s while navigating a warm `~/Downloads`,
    /// macOS 26.5.2, 2026-08-11; a 3-entry folder hit 723 ms and a 265-entry folder 57 ms,
    /// which is what "not about the directory" looks like in the data).
    ///
    /// The listing doesn't depend on the watch: entries are read, sorted, and cached
    /// before this is called. The watch only has to be in place before the user notices a
    /// change on disk. A change that lands between the read and the arm is caught by
    /// `Self::arm_and_reconcile`'s mtime check, since the new stream only reports what happens
    /// after it starts.
    pub fn start_watching_detached(&self, listing_id: &ListingId, path: &Path) {
        let listing_id = listing_id.clone();
        let path = path.to_path_buf();
        // Taken here, on the open path, not inside the task: the blocking pool can queue the
        // task under load, and a change in that wait must still count as "after the open".
        let opened_at = SystemTime::now();
        // `spawn_blocking`, not `spawn`: arming is a chain of blocking syscalls, so it must
        // not sit on a runtime worker. the host's runtime rather than `tokio::spawn_blocking` because
        // the sync `list_directory_start` path calls this from the IPC handler thread,
        // which has no Tokio runtime context.
        let watches = self.clone();
        self.0.side.host().runtime().spawn_blocking(move || {
            watches.arm_and_reconcile(&listing_id, &path, opened_at, |id, path| {
                watches.arm_listing_watch(id, path)
            });
        });
    }

    /// [`Self::start_watching`], after the latch an E2E spec may hold
    /// (`test_mode::wait_for_listing_arm_release`, a no-op outside E2E mode). The latch sits
    /// inside the arm, after `arm_and_reconcile`'s first stat, which is exactly where a slow
    /// fseventsd handshake puts the gap in production.
    fn arm_listing_watch(&self, listing_id: &ListingId, path: &Path) -> Result<(), String> {
        self.0.side.before_arming();
        self.start_watching(listing_id, path)
    }
}

/// The coarsest directory mtime a volume Cmdr watches can keep: FAT and some SMB
/// servers store 2 s ticks. APFS stores nanoseconds.
const MTIME_GRANULARITY: Duration = Duration::from_secs(2);

impl ListingWatches {
    /// Arms the watch, hands it back if the listing ended while we were arming, and
    /// re-reads the listing if the directory changed before the stream started.
    ///
    /// **Liveness.** `list_directory_end` removes the listing from the listing cache and
    /// then removes a watch that a detached arm may not have inserted yet, so the arm can
    /// land on a listing nobody will ever close again. Left alone that strands an FSEvents
    /// stream, its CFRunLoop thread, and a manager entry for the life of the process, each
    /// still costing `fseventsd` fan-out. The listing cache membership is the signal because
    /// `list_directory_end` is what clears it, and reading it is a plain lookup that doesn't
    /// bump `last_accessed_ms` (this is background work, not user activity — see
    /// `crates/cmdr-listing/CLAUDE.md`).
    ///
    /// **The change the stream can't see.** The stream starts "since now", and under
    /// fseventsd load the arm lands seconds after the read, so a create in that window was
    /// never shown until the user navigated away and back. One `stat` before and after the
    /// arm decides it ([`arm_missed_a_change`]); the full re-read runs only when the mtime
    /// says it must, so a huge folder doesn't pay a second readdir per navigation.
    ///
    /// `arm` is [`Self::start_watching`] in production; a test passes one that makes a change land
    /// while the arm is in flight.
    pub(super) fn arm_and_reconcile(
        &self,
        listing_id: &ListingId,
        path: &Path,
        opened_at: SystemTime,
        arm: impl FnOnce(&ListingId, &Path) -> Result<(), String>,
    ) {
        let mtime_before = dir_mtime(path);
        if let Err(e) = arm(listing_id, path) {
            log::warn!(target: "cmdr_lib::file_system::watcher", "Failed to start watcher: {}", e);
            return;
        }

        if !self.0.side.listings().contains(listing_id) {
            log::debug!(target: "cmdr_lib::file_system::watcher",
                "start_watching_detached: listing {} ended while arming, dropping the watch",
                listing_id
            );
            self.stop_watching(listing_id);
            return;
        }

        if arm_missed_a_change(mtime_before, dir_mtime(path), opened_at) {
            log::debug!(target: "cmdr_lib::file_system::watcher",
                "start_watching_detached: {} may have changed before its watch started, re-reading",
                LogPrivate::dir_path(path)
            );
            let lid = listing_id.clone();
            // The host's runtime: this runs on the blocking pool, outside any
            // Tokio context (see `handle_directory_change_incremental`).
            let watches = self.clone();
            self.0
                .side
                .host()
                .runtime()
                .spawn(async move { watches.handle_directory_change(&lid).await });
        }
    }
}

fn dir_mtime(path: &Path) -> Option<SystemTime> {
    std::fs::metadata(path).and_then(|m| m.modified()).ok()
}

/// Whether the directory may have changed between the listing's read and its watch
/// starting, so the listing must be re-read.
///
/// - The mtime moved across the arm: a child was created, removed, or renamed.
/// - The mtime before the arm is within [`MTIME_GRANULARITY`] of the open, or later. A
///   change in the same coarse tick as the last one leaves the mtime unchanged, and so
///   does one between the read and the first stat, so a recently touched directory
///   can't be trusted to have stood still. Real navigation rarely lands here.
/// - Either `stat` failed: the re-read sorts out a vanished or unreadable directory.
///
/// Edits inside an existing child don't touch the directory's mtime, so a size change in
/// the window is still missed; the next event on that file corrects it. Assumes the
/// volume's clock agrees with ours within a tick; a server clock running ahead only
/// costs extra re-reads.
pub(super) fn arm_missed_a_change(
    mtime_before: Option<SystemTime>,
    mtime_after: Option<SystemTime>,
    opened_at: SystemTime,
) -> bool {
    let (Some(before), Some(after)) = (mtime_before, mtime_after) else {
        return true;
    };
    if before != after {
        return true;
    }
    match opened_at.checked_sub(MTIME_GRANULARITY) {
        Some(trust_from) => before >= trust_from,
        None => true,
    }
}

/// The change watch, as the listing engine's first observer: a listing on a
/// volume that can carry a watch arms one on open (detached), and every close
/// disarms, after the cache removal like every observer.
struct WatchedListings(ListingWatches);

impl ListingWatches {
    /// The watch observer, for the listing host to install ahead of every other.
    pub fn observer(&self) -> Arc<dyn ListingObserver> {
        Arc::new(WatchedListings(self.clone()))
    }
}

impl ListingObserver for WatchedListings {
    fn id(&self) -> &'static str {
        "fs-watcher"
    }

    /// A routed volume answers `false` to `can_watch_listings` (a git
    /// snapshot's and an archive's paths aren't on disk, so the OS stream has
    /// nothing to arm on), which keeps every virtual path out by type.
    fn listing_opened(&self, opened: &OpenedListing<'_>) {
        // Past `can_watch_listings`, the listing is on a disk the OS watches, so its
        // path crosses to the native one the OS stream arms on (the plain form on
        // Windows: the reader's `located` takes either spelling).
        if opened.volume.can_watch_listings()
            && let Ok(native) = opened.path.to_native_plain()
        {
            self.0.start_watching_detached(opened.id, &native);
        }
    }

    fn listing_closed(&self, id: &ListingId) {
        self.0.stop_watching(id);
    }
}

impl ListingWatches {
    /// Stop watching a directory for a given listing.
    pub fn stop_watching(&self, listing_id: &ListingId) {
        self.0.side.stopped_watching(listing_id);
        let removed = self.0.watches.write_ignore_poison().remove(listing_id);

        // Drop OUTSIDE the lock. Dropping a `WatchedDirectory` tears an FSEvents run loop
        // down, and the teardown waits for the run loop to go idle before it joins the
        // stream's thread. Holding the manager's write lock across that made every
        // navigation's arm queue behind the previous listing's teardown, since the frontend
        // fires `listDirectoryEnd(old)` immediately before loading the new directory.
        drop(removed);
    }
}

/// Maps an FSEvents/inotify path to the watched listing's path space, returning the
/// rebased path when the event is for a direct child of the watched directory.
///
/// Two path-form mismatches make a raw `parent == dir_path` comparison silently drop
/// events, leaving the pane stale until the user re-navigates:
///
/// 1. **Firmlinks / well-known `/private` symlinks.** FSEvents reports canonical paths
///    (`/private/tmp/…`) while the listing cache holds the user-navigated form
///    (`/tmp/…`). `firmlinks::normalize_path` (the same canonicalization the index
///    uses) aligns both.
/// 2. **A symlinked watch root.** Google Drive exposes "My Drive" as a symlink
///    (`…/CloudStorage/GoogleDrive-…/My Drive` → `~/My Drive`), and FSEvents resolves
///    the watched symlink and reports events under the real target. `canonical_dir` is
///    `dir_path` with its symlinks resolved (see the caller); matching against it
///    catches this case. iCloud and Dropbox mount real directories, so they hit the
///    firmlink path above; only Google Drive needs this branch.
///
/// The returned path is always rebased onto `dir_path` so cache lookups (`has_entry`)
/// and diff entries stay consistent with the listing's own path space.
pub(super) fn rebase_event_path(event_path: &Path, dir_path: &Path, canonical_dir: &Path) -> Option<PathBuf> {
    let parent = event_path.parent()?;
    if parent == dir_path {
        return Some(event_path.to_path_buf());
    }
    let parent_normalized = firmlinks::normalize_path(&parent.to_string_lossy());
    let dir_normalized = firmlinks::normalize_path(&dir_path.to_string_lossy());
    let canonical_normalized = firmlinks::normalize_path(&canonical_dir.to_string_lossy());
    if parent_normalized == dir_normalized || parent_normalized == canonical_normalized {
        event_path.file_name().map(|name| dir_path.join(name))
    } else {
        None
    }
}

/// Whether an FSEvents/inotify path IS the watched directory itself rather than
/// something inside it, in either path form (see `rebase_event_path` for why a
/// listing's path and the OS's path can differ).
pub(super) fn event_targets_watch_root(event_path: &Path, dir_path: &Path, canonical_dir: &Path) -> bool {
    if event_path == dir_path || event_path == canonical_dir {
        return true;
    }
    let event_normalized = firmlinks::normalize_path(&event_path.to_string_lossy());
    event_normalized == firmlinks::normalize_path(&dir_path.to_string_lossy())
        || event_normalized == firmlinks::normalize_path(&canonical_dir.to_string_lossy())
}

/// Whether this batch says the watched directory itself was replaced, removed, or
/// renamed, so the pane's entries can no longer be trusted.
///
/// A content change on the root is deliberately NOT a trigger: every ordinary child
/// create or remove bumps the directory's own mtime, so counting it would send every
/// change down the full re-read path and cost the incremental path its point.
fn watch_root_identity_changed(changes: &[ListingChange], dir_path: &Path, canonical_dir: &Path) -> bool {
    changes.iter().any(|change| match change {
        ListingChange::Structural(path) => event_targets_watch_root(path, dir_path, canonical_dir),
        ListingChange::Content(_) | ListingChange::Rescan => false,
    })
}

impl ListingWatches {
    /// Processes individual file-system events incrementally instead of re-reading the whole directory.
    ///
    /// Falls back to `handle_directory_change` when the batch is too big or says the OS lost
    /// history (`ListingChange::Rescan`).
    pub(super) fn handle_directory_change_incremental(&self, listing_id: &ListingId, changes: Vec<ListingChange>) {
        if changes.len() > FULL_REREAD_THRESHOLD || changes.contains(&ListingChange::Rescan) {
            let lid = listing_id.clone();
            // The host's runtime instead of `tokio::spawn`: this runs on notify's
            // debouncer thread or the blocking pool, neither of which is in a Tokio
            // context. A runtime in hand works from any thread.
            let watches = self.clone();
            self.0
                .side
                .host()
                .runtime()
                .spawn(async move { watches.handle_directory_change(&lid).await });
            return;
        }

        // The watched directory's path, from the cache (without cloning its entries).
        let Some((_, listed_at)) = self.0.side.listings().location(listing_id) else {
            return;
        };
        // The folder crosses down once (a listing the OS watches is local, and every local
        // folder has a native path), then into the spelling the watch hands its event paths
        // on in (`listing_spelling_of`). On Windows `to_native` is the verbatim `\\?\D:\…`,
        // which no event path (`D:/…`) sits under, so every child change was dropped; on
        // macOS and Linux the two are one spelling.
        let Ok(native_dir) = listed_at.to_native() else {
            return;
        };
        let dir_path = cmdr_local::reading::listing_spelling_of(&native_dir);

        // Resolve the watched dir's symlinks once per batch, so events FSEvents reports
        // under a symlinked root's real target (Google Drive's "My Drive" → `~/My Drive`)
        // still match. This is a `realpath` syscall like the per-event `get_single_entry`
        // stats below, so it adds no new blocking class here; falls back to `dir_path` if
        // the dir vanished mid-batch (the re-read path handles a deleted watch root).
        let canonical_dir = std::fs::canonicalize(&dir_path).unwrap_or_else(|_| dir_path.clone());

        // A watch root that was itself removed, created, or renamed is a DIFFERENT
        // directory now, so classifying this batch's child events against the old entries
        // would keep everything the replacement took away. macOS reports a wholesale
        // replacement (a `git checkout` across branches, `rsync --delete`, unzipping over a
        // folder, a build regenerating its output dir) as Remove(Folder) + Create(Folder)
        // on the ROOT plus one Create per NEW child, and never a remove for the old ones.
        // Re-read instead: that diffs against disk, replaces the listing, and emits
        // `directory-deleted` plus stops the watch when the directory is really gone.
        if watch_root_identity_changed(&changes, &dir_path, &canonical_dir) {
            let lid = listing_id.clone();
            // The host's runtime, not `tokio::spawn`: see the fallback above.
            let watches = self.clone();
            self.0
                .side
                .host()
                .runtime()
                .spawn(async move { watches.handle_directory_change(&lid).await });
            return;
        }

        // Collect unique direct-child paths, rebased into the listing's path space (see
        // `rebase_event_path`).
        let mut unique_paths: HashSet<PathBuf> = HashSet::new();
        for change in &changes {
            if let ListingChange::Structural(path) | ListingChange::Content(path) = change
                && let Some(rebased) = rebase_event_path(path, &dir_path, &canonical_dir)
            {
                unique_paths.insert(rebased);
            }
        }

        if unique_paths.is_empty() {
            return;
        }

        // Stat every path BEFORE handing the batch over: the engine takes its locks
        // after, and a stat on a slow disk must not sit inside one. On Windows the stat
        // reads a case-only rename's old spelling as gone rather than answering for the
        // new name (`get_single_entry`'s doc).
        let host = self.0.side.host();
        let children: Vec<(PathBuf, Option<FileEntry>)> = unique_paths
            .into_iter()
            .map(|path| {
                let entry = get_single_entry(&path, host.listings()).ok();
                (path, entry)
            })
            .collect();

        self.0.side.listings().observe_children(listing_id, children);
    }

    /// Force a re-read of a directory listing, computing and emitting any diff.
    /// Called by the file watcher on change events, and also available as a Tauri
    /// command for cases where the watcher doesn't fire (e.g. rename-move on Linux).
    ///
    /// The engine re-reads through the listing's volume (`Listings::refresh`); this
    /// wrapper owns what the app does with the outcome: `directory-deleted` plus
    /// `stop_watching` when the directory is gone, and the `std::fs` re-read when
    /// nothing serves the volume any more. Returns once the re-read landed.
    pub async fn handle_directory_change(&self, listing_id: &ListingId) {
        log::debug!(target: "cmdr_lib::file_system::watcher", "handle_directory_change: listing_id={}", listing_id);

        let listings = self.0.side.listings();
        match listings.refresh(listing_id).await {
            RefreshOutcome::DirectoryGone(path) => self.directory_deleted(listing_id, &path),
            // Volume unregistered: fall back to std::fs for local paths.
            RefreshOutcome::NoVolume => self.reread_with_std_fs(&listings, listing_id).await,
            RefreshOutcome::Landed
            | RefreshOutcome::Superseded
            | RefreshOutcome::ListingGone
            | RefreshOutcome::Skipped => {}
        }
    }

    /// Re-reads every open listing, each through [`Self::handle_directory_change`], so one
    /// that's gone (a pane inside an archive whose extension was just taken off the list,
    /// now a plain file) tells its pane to land on the nearest folder that's there, the
    /// way a deleted folder does. Concurrent; returns once every re-read landed.
    pub async fn reread_every_listing(&self) {
        let ids: Vec<ListingId> = self
            .0
            .side
            .listings()
            .summaries()
            .into_iter()
            .map(|summary| summary.listing_id)
            .collect();
        futures_util::future::join_all(ids.iter().map(|id| self.handle_directory_change(id))).await;
    }

    /// The re-read for a listing whose volume nothing serves any more: `std::fs`,
    /// handed to the engine. The engine answers `NoVolume` again when more patches
    /// landed during the read than it checks one by one (`cmdr-listing`'s
    /// `patch_log.rs`), so this reads again, at most [`STD_FS_REREAD_ROUNDS`] times:
    /// a folder written to without pause must not keep it reading forever, and the
    /// writes past the last round send their own events.
    async fn reread_with_std_fs(&self, listings: &Listings, id: &ListingId) {
        for _ in 0..STD_FS_REREAD_ROUNDS {
            if self.reread_with_std_fs_once(listings, id).await != Some(RefreshOutcome::NoVolume) {
                return;
            }
        }
    }
}

/// How many `std::fs` reads one re-read may take, the first one included.
const STD_FS_REREAD_ROUNDS: usize = 3;

impl ListingWatches {
    /// One `std::fs` re-read. The ticket is taken BEFORE the read, so it dates the read.
    async fn reread_with_std_fs_once(&self, listings: &Listings, id: &ListingId) -> Option<RefreshOutcome> {
        let ticket = listings.begin_read(id)?;
        // `std::fs` reads native paths: a listing with none (a server URL whose volume
        // is gone) has nothing to read here, and waits for its volume to come back.
        let Ok(native) = ticket.path().to_native_plain() else {
            return None;
        };
        let host = self.0.side.host();
        match list_directory_core(&native, host.listings()) {
            Ok(entries) => Some(listings.refresh_from_entries(ticket, entries).await),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                let path = ticket.path().to_owned();
                self.directory_deleted(id, &path);
                None
            }
            Err(e) => {
                if e.kind() != std::io::ErrorKind::PermissionDenied {
                    log::warn!(target: "cmdr_lib::file_system::watcher", "Watcher: Failed to re-read directory: {}", e);
                }
                None
            }
        }
    }

    /// The watched directory itself is gone: tell the pane, and stop watching it.
    fn directory_deleted(&self, listing_id: &ListingId, path: &AppPath) {
        log::info!(target: "cmdr_lib::file_system::watcher",
            "Watcher: Directory deleted, notifying frontend: {}",
            LogPrivate::dir_path(path)
        );
        self.0.side.directory_deleted(listing_id, &path.wire());
        self.stop_watching(listing_id);
    }

    /// Flushes pending watcher events by re-reading every active watch.
    ///
    /// The debounce window has no synchronous flush, and the
    /// debouncer's window (plus FSEvents coalescing on macOS) adds 1–10 s of
    /// latency per FS mutation under E2E. This helper sidesteps the debouncer:
    /// it grabs every active listing_id, then `handle_directory_change` re-reads
    /// each one via the Volume trait, computes the diff, updates the listing cache,
    /// and emits a `directory-diff` event.
    ///
    /// Feature-gated to `playwright-e2e` so production builds can't accidentally
    /// bypass the debouncer (which exists to prevent thrash on bursts of events;
    /// tests don't need that: they need determinism).
    #[cfg(feature = "playwright-e2e")]
    pub async fn flush_all_watchers(&self) {
        let listing_ids: Vec<ListingId> = self.0.watches.read_ignore_poison().keys().cloned().collect();
        log::debug!(target: "cmdr_lib::file_system::watcher", "flush_all_watchers: flushing {} watches", listing_ids.len());
        for id in listing_ids {
            self.handle_directory_change(&id).await;
        }
        // handle_directory_change now enqueues into the coalescer; flush so the
        // emit happens before this returns (E2E callers expect synchronous flush).
        self.0.side.listings().flush_pending_diffs();
    }
}
