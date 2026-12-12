//! Quick Look's recent copies: a file copied out of an archive or off a phone or server stays
//! on disk for a short while after the panel moves off it, so going back to it shows at once
//! instead of pulling it again.
//!
//! - **Keyed by what it's a copy of**: volume id, app path, and the source's [`SourceStamp`]
//!   (size and modified time, plus the archive file's for an entry inside one), so a changed
//!   source never shows stale bytes. A source with no stamp isn't kept.
//! - **A copy on screen never expires.** Each [`ShownCopy`] handle the panel holds counts as a
//!   holder; [`TTL`] starts when the last holder lets go (the panel moved on or closed), and a
//!   reuse resets it.
//! - **Capped** at the smaller of 1% of the temp dir's drive and 10% of its free space, measured
//!   on each new copy; past it, the least recently used idle copy goes first.
//! - **One timer, set for the next deadline** (subscribe, don't poll), and everything goes on
//!   quit ([`forget_all`]). A crash leaves the copies to the viewer's `.cmdr-viewer-*` startup
//!   reaper, since they are viewer temps.
//!
//! The core ([`CopyCache`]) takes `now` and the budget as arguments, so its tests drive a clock
//! of their own; [`SharedCopies`] wires it to the real clock, the disk, and the timer.

use std::collections::HashMap;
use std::path::Path;
use std::sync::{Arc, LazyLock, Mutex};
use std::time::{Duration, Instant};

use super::source_stamp::SourceStamp;
use crate::file_viewer::host::pulls::PreviewTemp;
use crate::ignore_poison::IgnorePoison;

/// How long an idle copy stays after its last use.
pub(crate) const TTL: Duration = Duration::from_secs(120);

/// What a copy is a copy of.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub(crate) struct CopyKey {
    volume_id: String,
    path: String,
    stamp: SourceStamp,
}

impl CopyKey {
    /// The key for `path` (wire form) on `volume_id` at `stamp`.
    pub(crate) fn new(volume_id: &str, path: &str, stamp: SourceStamp) -> Self {
        Self {
            volume_id: volume_id.to_string(),
            path: path.to_string(),
            stamp,
        }
    }
}

/// One kept copy.
struct Entry {
    copy: Arc<PreviewTemp>,
    /// Bytes on disk.
    size: u64,
    /// Live [`ShownCopy`] handles: nonzero means on screen, so it neither expires nor goes.
    holders: usize,
    /// When the last holder let go, `None` while held.
    idle_since: Option<Instant>,
    /// Higher is more recent, for least-recently-used eviction.
    last_used: u64,
}

/// The kept copies, with no clock or disk of its own.
#[derive(Default)]
pub(crate) struct CopyCache {
    entries: HashMap<CopyKey, Entry>,
    total: u64,
    /// The cap taken at the last insert, which a release also evicts against.
    budget: u64,
    tick: u64,
}

/// Copies a call let go of. Dropping one removes its temp (unless a handle still holds it),
/// so callers drop these OUTSIDE the cache's lock.
pub(crate) type Released = Vec<Arc<PreviewTemp>>;

impl CopyCache {
    fn next_tick(&mut self) -> u64 {
        self.tick += 1;
        self.tick
    }

    /// The kept copy for `key`, now held once more, or `None`. A copy whose temp went from
    /// under it (removed by hand) is dropped and misses.
    pub(crate) fn take(&mut self, key: &CopyKey) -> Option<Arc<PreviewTemp>> {
        let tick = self.next_tick();
        let entry = self.entries.get_mut(key)?;
        if !entry.copy.temp_file.exists() {
            if let Some(gone) = self.entries.remove(key) {
                self.total = self.total.saturating_sub(gone.size);
            }
            return None;
        }
        entry.holders += 1;
        entry.idle_since = None;
        entry.last_used = tick;
        Some(Arc::clone(&entry.copy))
    }

    /// Keeps `copy` (`size` bytes) under `key`, held once, and evicts idle copies past
    /// `budget`. `Err(copy)` hands back a copy bigger than the whole budget, which isn't kept.
    /// A key already kept (two pulls of one file finished together) keeps the first copy.
    pub(crate) fn insert(
        &mut self,
        key: CopyKey,
        copy: PreviewTemp,
        size: u64,
        budget: u64,
    ) -> Result<(Arc<PreviewTemp>, Released), PreviewTemp> {
        self.budget = budget;
        if size > budget {
            return Err(copy);
        }
        if let Some(kept) = self.take(&key) {
            return Ok((kept, vec![Arc::new(copy)]));
        }
        let tick = self.next_tick();
        let copy = Arc::new(copy);
        self.entries.insert(
            key,
            Entry {
                copy: Arc::clone(&copy),
                size,
                holders: 1,
                idle_since: None,
                last_used: tick,
            },
        );
        self.total += size;
        Ok((copy, self.evict_over_budget()))
    }

    /// One holder of `key` let go at `now`: the last one starts its [`TTL`].
    pub(crate) fn release(&mut self, key: &CopyKey, now: Instant) -> Released {
        let tick = self.next_tick();
        if let Some(entry) = self.entries.get_mut(key) {
            entry.holders = entry.holders.saturating_sub(1);
            entry.last_used = tick;
            if entry.holders == 0 {
                entry.idle_since = Some(now);
            }
        }
        self.evict_over_budget()
    }

    /// Lets go of every idle copy whose [`TTL`] ran out by `now`.
    pub(crate) fn expire(&mut self, now: Instant) -> Released {
        let expired: Vec<CopyKey> = self
            .entries
            .iter()
            .filter(|(_, entry)| entry.idle_since.is_some_and(|since| since + TTL <= now))
            .map(|(key, _)| key.clone())
            .collect();
        expired.iter().filter_map(|key| self.remove(key)).collect()
    }

    /// When the next idle copy expires, `None` when none is idle.
    pub(crate) fn next_deadline(&self) -> Option<Instant> {
        self.entries
            .values()
            .filter_map(|entry| entry.idle_since.map(|since| since + TTL))
            .min()
    }

    /// Lets go of every copy, held or not (on quit).
    pub(crate) fn clear(&mut self) -> Released {
        self.total = 0;
        self.entries.drain().map(|(_, entry)| entry.copy).collect()
    }

    /// Bytes the kept copies hold.
    #[cfg(test)]
    pub(crate) fn total_bytes(&self) -> u64 {
        self.total
    }

    /// Whether a copy is kept under `key`.
    #[cfg(test)]
    pub(crate) fn holds(&self, key: &CopyKey) -> bool {
        self.entries.contains_key(key)
    }

    fn remove(&mut self, key: &CopyKey) -> Option<Arc<PreviewTemp>> {
        let entry = self.entries.remove(key)?;
        self.total = self.total.saturating_sub(entry.size);
        Some(entry.copy)
    }

    /// Lets go of idle copies, least recently used first, until the total fits the budget.
    /// Held copies stay whatever they weigh: the panel is showing them.
    fn evict_over_budget(&mut self) -> Released {
        let mut released = Vec::new();
        while self.total > self.budget {
            let oldest = self
                .entries
                .iter()
                .filter(|(_, entry)| entry.holders == 0)
                .min_by_key(|(_, entry)| entry.last_used)
                .map(|(key, _)| key.clone());
            let Some(key) = oldest else { break };
            released.extend(self.remove(&key));
        }
        released
    }
}

/// The smaller of 1% of a drive's size and 10% of its free space: the most Quick Look's kept
/// copies may hold.
pub(crate) fn budget_for(total_bytes: u64, available_bytes: u64) -> u64 {
    (total_bytes / 100).min(available_bytes / 10)
}

/// The budget for the drive holding `dir`, measured now (`statfs` cost on most calls,
/// `cmdr_local::live_space`). Zero, so nothing is kept, when the drive can't be asked.
fn budget_at(dir: &Path) -> u64 {
    let Some(existing) = dir.ancestors().find(|ancestor| ancestor.exists()) else {
        return 0;
    };
    match cmdr_local::live_space::live_volume_space(&existing.to_string_lossy()) {
        Some(space) => match (space.total_bytes(), space.available_bytes()) {
            (Some(total), Some(available)) => budget_for(total, available),
            _ => 0,
        },
        None => 0,
    }
}

/// The cache wired to the real clock, the disk, and the expiry timer.
pub(crate) struct SharedCopies {
    cache: Mutex<CopyCache>,
    /// The one pending expiry, replaced whenever the next deadline changes.
    timer: Mutex<Option<tauri::async_runtime::JoinHandle<()>>>,
}

/// Quick Look's kept copies, process-wide like the panel.
pub(crate) static COPIES: LazyLock<SharedCopies> = LazyLock::new(SharedCopies::new);

impl SharedCopies {
    fn new() -> Self {
        Self {
            cache: Mutex::new(CopyCache::default()),
            timer: Mutex::new(None),
        }
    }

    /// A cache of its own, for a test that mustn't share the process-wide one.
    #[cfg(test)]
    pub(crate) fn leaked() -> &'static Self {
        Box::leak(Box::new(Self::new()))
    }

    /// The kept copy for `key`, as a handle the panel holds, or `None`.
    pub(crate) fn take(&'static self, key: &CopyKey) -> Option<ShownCopy> {
        let copy = self.cache.lock_ignore_poison().take(key)?;
        // Held now, so it no longer has a deadline.
        self.reschedule();
        Some(ShownCopy {
            copy,
            held: Some((self, key.clone())),
        })
    }

    /// Keeps a fresh `copy` under `key` (when it has one and fits), as a handle the panel
    /// holds. Measures the budget for the copy's drive now.
    pub(crate) fn keep(&'static self, key: Option<CopyKey>, copy: PreviewTemp) -> ShownCopy {
        let Some(key) = key else {
            return ShownCopy::uncached(copy);
        };
        let size = std::fs::metadata(&copy.temp_file).map(|meta| meta.len()).unwrap_or(0);
        let budget = copy.temp_file.parent().map(budget_at).unwrap_or(0);
        let inserted = self.cache.lock_ignore_poison().insert(key.clone(), copy, size, budget);
        match inserted {
            Ok((copy, released)) => {
                drop(released);
                ShownCopy {
                    copy,
                    held: Some((self, key)),
                }
            }
            Err(copy) => ShownCopy::uncached(copy),
        }
    }

    fn release(&'static self, key: &CopyKey) {
        let released = self.cache.lock_ignore_poison().release(key, Instant::now());
        drop(released);
        self.reschedule();
    }

    /// Lets go of every copy whose time ran out, then waits for the next one.
    fn expire_due(&'static self) {
        let released = self.cache.lock_ignore_poison().expire(Instant::now());
        drop(released);
        self.reschedule();
    }

    /// Points the one timer at the next deadline, or stops it when nothing is idle.
    fn reschedule(&'static self) {
        // The timer's lock first, then the deadline: two reschedules racing can't leave the
        // timer on a deadline the other one already moved.
        let mut timer = self.timer.lock_ignore_poison();
        let deadline = self.cache.lock_ignore_poison().next_deadline();
        if let Some(pending) = timer.take() {
            pending.abort();
        }
        if let Some(deadline) = deadline {
            *timer = Some(tauri::async_runtime::spawn(async move {
                tokio::time::sleep_until(tokio::time::Instant::from_std(deadline)).await;
                self.expire_due();
            }));
        }
    }

    /// Lets go of every copy and stops the timer.
    fn forget_all(&'static self) {
        let released = self.cache.lock_ignore_poison().clear();
        drop(released);
        if let Some(pending) = self.timer.lock_ignore_poison().take() {
            pending.abort();
        }
    }
}

/// Lets go of every kept copy, on quit. A copy the panel still shows goes when its handle
/// does; the caller drops that too.
pub(crate) fn forget_all() {
    COPIES.forget_all();
}

/// A copy the panel shows. While it lives the copy is on screen; dropping it starts the
/// kept copy's [`TTL`], or removes a copy that isn't kept.
#[derive(Debug)]
pub(crate) struct ShownCopy {
    copy: Arc<PreviewTemp>,
    held: Option<(&'static SharedCopies, CopyKey)>,
}

impl std::fmt::Debug for SharedCopies {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("SharedCopies")
    }
}

impl ShownCopy {
    /// A copy nothing keeps: it goes with this handle.
    pub(crate) fn uncached(copy: PreviewTemp) -> Self {
        Self {
            copy: Arc::new(copy),
            held: None,
        }
    }

    /// The copy on disk.
    pub(crate) fn temp_file(&self) -> &Path {
        &self.copy.temp_file
    }
}

impl Drop for ShownCopy {
    fn drop(&mut self) {
        if let Some((copies, key)) = self.held.take() {
            copies.release(&key);
        }
    }
}

#[cfg(test)]
#[path = "copy_cache_test.rs"]
mod tests;
