//! Where the folders a copy or a move runs between really are, written down before it writes anything:
//! its undo trusts a link on the way to either end only while the path still leads there
//! (`crates/cmdr-operation-log/DETAILS.md` § "Where a transfer's folders led").

use std::collections::HashSet;
use std::hash::Hash;
use std::path::Path;

use cmdr_fs::app_path::{AppPath, AppPathBuf, PathArithmetic};
use cmdr_fs::volume::{BackendKind, RealPath, Volume, VolumeId};
use cmdr_operation_log::OpJournal;
use cmdr_operation_log::store::{LedTo, Way};

use super::super::state::WriteOperationState;
use super::OpScope;

/// How many folders the picked items may come out of. Search results can come out of thousands, each a
/// question to a server; past this, the rest are left out, and an undo behind a link there keeps the copy.
const MOST_FOLDERS: usize = 64;

/// Writes down where `sources`' folders and `destination` lead, for a transfer between two volumes.
/// Nothing for an operation that isn't journaled.
pub(crate) async fn record_ways(
    state: &WriteOperationState,
    source: (&dyn Volume, &[AppPathBuf]),
    destination: (&dyn Volume, &AppPath),
) {
    let (Some(journal), Some((from, to))) = (recording(state.scope()), &state.journal_volumes) else {
        return;
    };
    let mut ways = Vec::new();
    if may_go_through_links(source.0) {
        for folder in first_folders(source.1.iter().filter_map(|path| path.parent())) {
            ways.extend(way_to(source.0, from, folder).await);
        }
    }
    if may_go_through_links(destination.0) {
        ways.extend(way_to(destination.0, to, destination.1).await);
    }
    journal.record_ways(ways);
}

/// The operation's journal, where it keeps anything: nothing else is worth a question to a server.
fn recording(scope: &OpScope) -> Option<&OpJournal> {
    scope.journal().filter(|journal| journal.is_recording())
}

/// The first [`MOST_FOLDERS`] of `folders`, each once.
fn first_folders<T: Hash + Eq + Copy>(folders: impl Iterator<Item = T>) -> Vec<T> {
    let mut seen = HashSet::new();
    folders
        .filter(|folder| seen.insert(*folder))
        .take(MOST_FOLDERS)
        .collect()
}

/// A view over an archive or a repo has its links inside it, none of them on the way to a drive's file.
fn may_go_through_links(volume: &dyn Volume) -> bool {
    let kind = volume.backend_kind();
    kind.has_symlinks() && !matches!(kind, BackendKind::Archive | BackendKind::Restic)
}

/// Where `folder` leads, or the nearest folder above it that's there: the transfer makes the rest itself.
/// `None` for one that leads to itself, past no link, and for one nobody can say anything of.
async fn way_to(volume: &dyn Volume, volume_id: &VolumeId, folder: &AppPath) -> Option<Way> {
    let way = |at: &AppPath, led_to| Way {
        volume_id: volume_id.clone(),
        at: at.wire().into_owned(),
        led_to,
    };
    let mut at = folder;
    loop {
        match volume.resolved_path(at).await {
            RealPath::At(real) if *real == *at => return None,
            RealPath::At(real) => return Some(way(at, LedTo::Place(real.wire().into_owned()))),
            RealPath::NotThere => {}
            RealPath::CantSay => {
                if let Some(node) = volume.reached_node(at).await {
                    return Some(way(at, LedTo::Node(node)));
                }
                // Not there yet, or a server that says neither.
            }
        }
        at = at.parent().filter(|above| above.starts_with(volume.root()))?;
    }
}

/// [`record_ways`] for a transfer the local engine runs. Blocking.
pub(crate) fn record_local_ways<'a>(
    scope: &OpScope,
    sources: impl Iterator<Item = &'a Path> + Clone,
    destination: &Path,
) {
    let Some(journal) = recording(scope) else { return };
    let mut ways = Vec::new();
    for folder in first_folders(sources.clone().filter_map(Path::parent)) {
        ways.extend(local_way_to(scope.local_ids_for(folder, Some(destination)).0, folder));
    }
    if let Some(source) = sources.clone().next() {
        ways.extend(local_way_to(
            scope.local_ids_for(source, Some(destination)).1,
            destination,
        ));
    }
    journal.record_ways(ways);
}

/// [`way_to`] on this computer's disks, as the local volume's `resolved_path` spells it.
fn local_way_to(volume_id: &VolumeId, folder: &Path) -> Option<Way> {
    let (at, real) = folder
        .ancestors()
        .find_map(|at| Some((at, cmdr_fs::disk::canonicalize(at).ok()?)))?;
    let real = cmdr_fs::name_fold::without_data_volume(&real);
    let (at, place) = [at, &real].map(crate::wire_paths::engine_text).into();
    (at != place).then(|| Way {
        volume_id: volume_id.clone(),
        at,
        led_to: LedTo::Place(place),
    })
}
