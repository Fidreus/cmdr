//! What a compress that MOVES its sources read, so the permanent delete that
//! follows it ("Move into the archive") takes only originals that are still what
//! went into the archive.
//!
//! The compress's planning walk stamps every file it plans BEFORE its bytes are
//! read ([`PackedOriginals`]), and the stamps wait on the engine under the
//! compress's operation id ([`PackedOriginalsStore`]) until the delete names it
//! (`WriteOperationConfig::packed_by`, `delete/packed_sweep.rs`).
//!
//! ❗ Stricter than a move's `SourceStamp` (`transfer/volume/source_sweep.rs`),
//! where a field no backend reports drops out of the comparison: here a file
//! whose stamp can't show a later save is [`Verdict::Unproven`] and stays. The
//! delete is permanent, may come hours after the read, and the archive holds the
//! only other copy. `delete/DETAILS.md` § "Originals a compress packed".

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use cmdr_fs::app_path::{AppPath, AppPathBuf};
use cmdr_fs::entry::{FileEntry, ListedNode};
use cmdr_fs::ignore_poison::IgnorePoison;
use cmdr_fs::os_junk_files::OsJunkFiles;
use cmdr_fs::volume::{LaneKey, Volume};

use super::ledger::{NodeId, WrittenIdentity};
use super::state::WriteOperationState;
use super::wire_paths::os_key_under;

/// How old a file on a server or phone must be when it's stamped: its clock is
/// whole seconds and may run a little behind this computer's.
const LISTED_SETTLE: Duration = Duration::from_secs(10);
/// The same on a local disk that keeps coarse dates (FAT's two seconds).
const COARSE_SETTLE: Duration = Duration::from_secs(2);
/// The same on a local disk with sub-millisecond dates, whose clock still moves
/// in ticks of a few milliseconds.
const FINE_SETTLE: Duration = Duration::from_millis(100);

/// What a local file's `lstat` says, everything a save moves.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct LocalStamp {
    size: u64,
    modified: Option<SystemTime>,
    node: Option<NodeId>,
    /// The inode's change time, which a save that puts the old date back
    /// (`rsync -t`, `cp -p`) still moves. `None` where it proves nothing or
    /// moves without a save: Windows, a hard-linked file (deleting its other
    /// link moves it), and an online-only one (the compress's own read downloads
    /// it).
    changed: Option<(i64, i64)>,
}

/// How a file looked, by the most exact answer its volume has: an `lstat` on a
/// local disk, else its listing row.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Look {
    Local(LocalStamp),
    Listed {
        size: Option<u64>,
        modified_at: Option<u64>,
        node: Option<ListedNode>,
    },
}

impl Look {
    fn of_listed(entry: &FileEntry) -> Self {
        Self::Listed {
            size: entry.size,
            // Epoch 0 is how a server without a date fills the field.
            modified_at: entry.modified_at.filter(|seconds| *seconds > 0),
            node: entry.node_id,
        }
    }

    /// The local file at `path`, the link itself for a link. A syscall: call it
    /// off the async runtime.
    fn of_local(path: &Path) -> std::io::Result<Self> {
        let metadata = std::fs::symlink_metadata(path)?;
        let changed =
            crate::local_disk::change_time(&metadata).filter(|_| !cmdr_fs::cloud_files::is_online_only_at(path));
        Ok(Self::Local(LocalStamp {
            size: metadata.len(),
            modified: metadata.modified().ok(),
            node: WrittenIdentity::node_of_stat(path, &metadata),
            changed,
        }))
    }

    /// Whether `now` is the same file, untouched, as far as both can say.
    fn matches(&self, now: &Self) -> bool {
        match (self, now) {
            (Self::Local(before), Self::Local(now)) => {
                before.size == now.size
                    && before.modified == now.modified
                    && before.node == now.node
                    && (before.changed.is_none() || before.changed == now.changed)
            }
            _ => self == now,
        }
    }

    /// Whether a save made after `read_from` would show: the file needs a date,
    /// and one far enough back that the save can't land on the same clock tick.
    fn shows_a_save_after(&self, read_from: SystemTime) -> bool {
        let (modified, settle) = match self {
            Self::Local(LocalStamp { modified: None, .. }) | Self::Listed { modified_at: None, .. } => return false,
            Self::Local(LocalStamp {
                modified: Some(modified),
                ..
            }) => {
                // A date before 1970 has no sub-second part to read, so it counts as coarse
                let nanos = modified.duration_since(UNIX_EPOCH).unwrap_or_default().subsec_nanos();
                let coarse = nanos.is_multiple_of(1_000_000);
                (*modified, if coarse { COARSE_SETTLE } else { FINE_SETTLE })
            }
            Self::Listed {
                modified_at: Some(seconds),
                ..
            } => match UNIX_EPOCH.checked_add(Duration::from_secs(*seconds)) {
                Some(modified) => (modified, LISTED_SETTLE),
                None => return false,
            },
        };
        modified.checked_add(settle).is_some_and(|settled| settled <= read_from)
    }
}

/// How one file looked when the compress planned it.
#[derive(Debug, Clone, Copy)]
struct Stamp {
    look: Look,
    /// Whether a save after the stamp would show in it.
    shows_saves: bool,
}

impl Stamp {
    fn new(look: Look, read_from: SystemTime) -> Self {
        Self {
            look,
            shows_saves: look.shows_a_save_after(read_from),
        }
    }

    fn judge(&self, now: &Look) -> Verdict {
        if !self.look.matches(now) {
            Verdict::Changed
        } else if self.shows_saves {
            Verdict::Unchanged
        } else {
            Verdict::Unproven
        }
    }
}

/// Whether an original is still what went into the archive.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Verdict {
    /// It is: the delete may take it.
    Unchanged,
    /// It isn't, or it never went in as this file.
    Changed,
    /// Nothing shows a change, and nothing could have.
    Unproven,
    /// Nothing is there any more.
    Gone,
}

/// Everything one compress packed, as it looked before its bytes were read.
pub(crate) struct PackedOriginals {
    /// The device it read from: a delete on another one that happens to use the
    /// same paths (two phones) is vouched for by nothing here.
    lane: LaneKey,
    /// Keyed by app path, as the plan's walk named each file.
    files: HashMap<AppPathBuf, (Option<Stamp>, u64)>,
    folders: HashSet<AppPathBuf>,
    /// For sources INSIDE a zip: that zip, as it was before the walk. Its entries
    /// change only when the zip does, so it answers for all of them.
    archive: Option<(AppPathBuf, Option<Stamp>)>,
    /// What the compress left out: a folder holding nothing else goes with it.
    os_junk: OsJunkFiles,
    /// When the walk began, by this computer's clock: before every stamp.
    read_from: SystemTime,
}

impl PackedOriginals {
    /// An empty record for a compress about to walk `source`.
    pub(crate) fn starting_on(source: &dyn Volume, os_junk: OsJunkFiles) -> Self {
        Self {
            lane: source.lane_key(),
            files: HashMap::new(),
            folders: HashSet::new(),
            archive: None,
            os_junk,
            read_from: crate::rt::wall_now(),
        }
    }

    /// Records a file the plan packs, from what [`look_at`] saw of it.
    fn note_file(&mut self, file: AppPathBuf, look: Option<Look>, size: u64) {
        let stamp = look.map(|look| Stamp::new(look, self.read_from));
        self.files.insert(file, (stamp, size));
    }

    /// Records the zip the sources are inside, `None` for one that couldn't be read.
    fn note_archive(&mut self, archive: AppPathBuf, look: Option<Look>) {
        let stamp = look.map(|look| Stamp::new(look, self.read_from));
        self.archive = Some((archive, stamp));
    }

    pub(crate) fn was_read_from(&self, volume: &dyn Volume) -> bool {
        self.lane == volume.lane_key()
    }

    pub(crate) fn walked(&self, folder: &AppPath) -> bool {
        self.folders.contains(folder)
    }

    pub(crate) fn packed(&self, file: &AppPath) -> bool {
        self.files.contains_key(file)
    }

    pub(crate) fn size_of(&self, file: &AppPath) -> u64 {
        // A file nothing recorded adds nothing to the progress total
        self.files.get(file).map_or(0, |(_, size)| *size)
    }

    /// Whether the compress was asked to leave this listed file out.
    pub(crate) fn left_out_as_junk(&self, entry: &FileEntry) -> bool {
        self.os_junk.leaves_out_str(&entry.name.wire(), false)
    }

    /// The files and bytes the delete's progress counts up to.
    pub(crate) fn totals(&self) -> (usize, u64) {
        (self.files.len(), self.files.values().map(|(_, size)| *size).sum())
    }

    /// Whether the zip at `archive` is still the one the sources were read from.
    /// Blocking when `volume` is local.
    fn judge_archive(&self, archive: &AppPath, now: &Look) -> Verdict {
        match &self.archive {
            Some((packed, Some(stamp))) if &**packed == archive => stamp.judge(now),
            _ => Verdict::Unproven,
        }
    }
}

/// How `path` looks on `volume` now: an `lstat` where the volume is a local disk
/// (off the runtime, on its blocking pool), else what `listed` says.
async fn look_at(state: &WriteOperationState, volume: &dyn Volume, path: &AppPath, listed: &FileEntry) -> Option<Look> {
    match local_file(volume, path) {
        Some(file) => state
            .scope()
            .host()
            .runtime()
            .spawn_blocking(move || Look::of_local(&file).ok())
            .await
            .ok()
            .flatten(),
        None => Some(Look::of_listed(listed)),
    }
}

/// The OS's path of `path` when `volume` is a local disk.
pub(crate) fn local_file(volume: &dyn Volume, path: &AppPath) -> Option<PathBuf> {
    if !volume.supports_local_fs_access() {
        return None;
    }
    os_key_under(&volume.local_path()?, path)
}

/// Stamps `file`, which the plan is about to pack, when this compress keeps a record.
pub(crate) async fn stamp_planned_file(
    state: &WriteOperationState,
    volume: &dyn Volume,
    file: &AppPath,
    listed: &FileEntry,
) {
    if !keeps_a_record(state) {
        return;
    }
    let look = look_at(state, volume, file, listed).await;
    // The plan refuses a file of unknown size, and this only feeds a progress total.
    let size = listed.size.unwrap_or(0);
    note(state, |record| record.note_file(file.to_owned(), look, size));
}

/// Stamps the zip at `archive` on `parent`, for sources inside it, before the walk.
pub(crate) async fn stamp_source_archive(state: &WriteOperationState, parent: &dyn Volume, archive: AppPathBuf) {
    if !keeps_a_record(state) {
        return;
    }
    let look = match parent.get_metadata(&archive).await {
        Ok(entry) => look_at(state, parent, &archive, &entry).await,
        Err(_) => None,
    };
    note(state, |record| record.note_archive(archive, look));
}

/// Judges the file at `path`, which `listed` describes: on a local disk by its
/// own `lstat` right now.
pub(crate) async fn judge_file(
    state: &WriteOperationState,
    volume: &dyn Volume,
    packed: &PackedOriginals,
    path: &AppPath,
    listed: &FileEntry,
) -> Verdict {
    let Some((Some(stamp), _)) = packed.files.get(path) else {
        return Verdict::Unproven;
    };
    let stamp = *stamp;
    let Some(file) = local_file(volume, path) else {
        return stamp.judge(&Look::of_listed(listed));
    };
    state
        .scope()
        .host()
        .runtime()
        .spawn_blocking(move || judge_local(&stamp, &file))
        .await
        .unwrap_or(Verdict::Unproven)
}

fn judge_local(stamp: &Stamp, file: &Path) -> Verdict {
    match Look::of_local(file) {
        Ok(now) => stamp.judge(&now),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Verdict::Gone,
        Err(_) => Verdict::Unproven,
    }
}

/// Judges the zip the sources sit in, right before the edit that drops them from it.
pub(crate) async fn judge_source_archive(
    state: &WriteOperationState,
    parent: &dyn Volume,
    packed: &PackedOriginals,
    archive: &AppPath,
) -> Verdict {
    let Ok(entry) = parent.get_metadata(archive).await else {
        return Verdict::Unproven;
    };
    match look_at(state, parent, archive, &entry).await {
        Some(now) => packed.judge_archive(archive, &now),
        None => Verdict::Unproven,
    }
}

/// Runs `note` on this operation's record, if it keeps one.
fn note(state: &WriteOperationState, note: impl FnOnce(&mut PackedOriginals)) {
    if let Some(record) = state.packed_originals.lock_ignore_poison().as_mut() {
        note(record);
    }
}

fn keeps_a_record(state: &WriteOperationState) -> bool {
    state.packed_originals.lock_ignore_poison().is_some()
}

/// Records a folder the plan's walk listed, when this compress keeps a record.
pub(crate) fn note_walked_folder(state: &WriteOperationState, folder: &AppPath) {
    note(state, |record| {
        record.folders.insert(folder.to_owned());
    });
}

/// Hands a finished compress's record to the engine's store, for the delete to come.
pub(crate) fn keep_record(state: &WriteOperationState, operation_id: &str) {
    if let Some(record) = state.packed_originals.lock_ignore_poison().take() {
        state.scope().stores().packed_originals().keep(operation_id, record);
    }
}

/// The records of finished compresses whose originals haven't gone yet. In
/// memory: a delete that finds none keeps every original.
// DEFAULT-OK: empty is the store of an engine that has compressed nothing yet
#[derive(Default)]
pub(crate) struct PackedOriginalsStore {
    /// Oldest first.
    records: Mutex<Vec<(String, Arc<PackedOriginals>)>>,
}

/// How many files the waiting records may hold together, a few dozen MB. The
/// newest record always stays, whatever its size.
const MAX_WAITING_FILES: usize = 200_000;

impl PackedOriginalsStore {
    /// Keeps the record of compress `operation_id`, dropping the oldest ones
    /// past [`MAX_WAITING_FILES`].
    pub(crate) fn keep(&self, operation_id: &str, record: PackedOriginals) {
        self.keep_within(operation_id, record, MAX_WAITING_FILES);
    }

    fn keep_within(&self, operation_id: &str, record: PackedOriginals, max_files: usize) {
        let mut records = self.records.lock_ignore_poison();
        records.push((operation_id.to_string(), Arc::new(record)));
        while records.len() > 1 && records.iter().map(|(_, r)| r.files.len()).sum::<usize>() > max_files {
            records.remove(0);
        }
    }

    /// The record of compress `operation_id`. It stays, so a delete that failed
    /// half way can be tried again.
    pub(crate) fn of(&self, operation_id: &str) -> Option<Arc<PackedOriginals>> {
        let records = self.records.lock_ignore_poison();
        records
            .iter()
            .find(|(id, _)| id == operation_id)
            .map(|(_, record)| Arc::clone(record))
    }

    /// Lets go of a record whose delete finished.
    pub(crate) fn release(&self, operation_id: &str) {
        self.records.lock_ignore_poison().retain(|(id, _)| id != operation_id);
    }
}

#[cfg(test)]
#[path = "packed_originals_tests.rs"]
mod tests;
