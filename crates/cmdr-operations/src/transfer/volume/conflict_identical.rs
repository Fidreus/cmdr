//! The volume resolver's half of comparing a clash's two files
//! (`../../conflict_compare.rs`): which files a clash puts side by side, the
//! skip-identical check before anyone is asked, and the volume ids a prompt
//! names. `conflict.rs` asks; the bytes are `cmdr_fs`'s.

use std::path::Path;
use std::sync::Arc;

use cmdr_fs::app_path::AppPath;
use cmdr_fs::entry::FileEntry;
use cmdr_fs::log_private::LogPrivate;
use cmdr_fs::volume::{EntryKind, Volume};

use super::super::super::conflict_compare::{
    ClashFile, ClashReadSides, identical_candidate, identical_for_skip, readable_sides,
};
use super::super::super::state::WriteOperationState;
use super::super::transfer_probe::{DriverPhase, TaskPhase, current_task_phase, set_task_phase};

/// One end of a clash: its volume, its path there, and its size when the
/// caller already knows it.
type ClashEnd<'a> = (&'a Arc<dyn Volume>, &'a AppPath, Option<u64>);

/// A clash skip identical may settle: two files whose kinds the resolver has
/// already seen to be a file landing on a plain file.
pub(super) struct IdenticalClash<'a> {
    pub(super) source: ClashEnd<'a>,
    pub(super) destination: ClashEnd<'a>,
}

impl IdenticalClash<'_> {
    /// `Some(true)` when both are plain files with the same size and the same
    /// bytes, counted as an identical skip; `Some(false)` otherwise (a link, a
    /// size that differs or is unknown, a side that can't be read: the clash
    /// goes on to the policy or the person); `None` when the operation stopped.
    pub(super) async fn is_identical(
        &self,
        state: &Arc<WriteOperationState>,
        operation_id: &str,
        dest_path: &Path,
    ) -> Option<bool> {
        let Some(sides) = identical_candidate(self.readable_sides().await) else {
            return Some(false);
        };
        let identical = compare_in_phase(state, operation_id, dest_path, &sides).await?;
        if identical {
            state.note_skipped_identical();
            log::info!(
                target: "conflict_resolution",
                "skipping {}: the destination already holds the same bytes",
                LogPrivate::path(dest_path)
            );
        }
        Some(identical)
    }

    /// Both files, when a stat of each says it's a plain file: ❌ never a link
    /// (the engine carries one as itself, so its target's bytes say nothing).
    /// A stat that fails is no answer, and nothing is compared.
    async fn readable_sides(&self) -> Option<ClashReadSides> {
        let source = stat_side(self.source).await?;
        let destination = stat_side(self.destination).await?;
        readable_sides(source, destination)
    }
}

/// One end of a clash as a stat sees it: its kind, and the file to read.
async fn stat_side((volume, path, size): ClashEnd<'_>) -> Option<(EntryKind, ClashFile)> {
    let entry = volume.get_metadata(path).await.ok()?;
    Some((EntryKind::of(&entry), clash_file((volume, path, size), &entry)))
}

/// The stat just taken wins over the caller's size: a source's comes from the
/// preview scan, which can be minutes old, and a stale `0` on both sides reads
/// as two empty files, `Same` unread.
fn clash_file((volume, path, size): ClashEnd<'_>, entry: &FileEntry) -> ClashFile {
    ClashFile {
        volume: Arc::clone(volume),
        path: path.to_owned(),
        size: entry.size.or(size),
    }
}

/// The files a Stop prompt keeps for a requested comparison, from the stats it
/// just took for its dates (`None` where one failed): plain files on both
/// sides only, the kinds read off those stats (a link reports as one).
pub(super) fn prompt_sides(
    source: (ClashEnd<'_>, Option<&FileEntry>),
    destination: (ClashEnd<'_>, Option<&FileEntry>),
) -> Option<ClashReadSides> {
    let side = |(end, entry): (ClashEnd<'_>, Option<&FileEntry>)| {
        let entry = entry?;
        Some((EntryKind::of(entry), clash_file(end, entry)))
    };
    readable_sides(side(source)?, side(destination)?)
}

/// [`identical_for_skip`] under the probe phase that names it: the task's when
/// a merge walker compares a nested clash, else the driver's. No counter moves
/// while two files are compared, so a dump taken meanwhile has to say why.
async fn compare_in_phase(
    state: &Arc<WriteOperationState>,
    operation_id: &str,
    dest_path: &Path,
    sides: &ClashReadSides,
) -> Option<bool> {
    let task_phase = current_task_phase();
    let driver = match task_phase {
        Some(_) => None,
        None => state.scope().stores().probes().get(operation_id),
    };
    if task_phase.is_some() {
        set_task_phase(TaskPhase::ComparingContents);
    } else if let Some(probe) = &driver {
        probe.set_driver_phase_at(DriverPhase::ComparingContents, None, dest_path);
    }
    let identical = identical_for_skip(state, sides).await;
    if let Some(phase) = task_phase {
        set_task_phase(phase);
    } else if let Some(probe) = &driver {
        probe.set_driver_phase_at(DriverPhase::ResolvingConflict, None, dest_path);
    }
    identical
}

/// The volume ids this transfer runs between, for the prompt: the sides it
/// captured at start, else its journal target. `None` for an operation that
/// recorded neither (an engine test driving the body directly).
pub(super) fn transfer_volume_ids(state: &WriteOperationState) -> (Option<String>, Option<String>) {
    if let Some(sides) = &state.sides {
        return (
            Some(sides.source.volume_id.clone()),
            Some(sides.destination.volume_id.clone()),
        );
    }
    match &state.journal_volumes {
        Some((source, destination)) => (Some(source.clone()), Some(destination.clone())),
        None => (None, None),
    }
}

#[cfg(test)]
#[path = "conflict_identical_tests.rs"]
mod tests;
