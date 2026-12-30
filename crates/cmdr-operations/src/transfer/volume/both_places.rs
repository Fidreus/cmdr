//! Finishes one file that a stopped volume move left in both places: compares the two, and has the
//! source sweep take the original when they're the same. What has to hold, and why: `crate::both_places`.
//!
//! ❗ The delete itself is `source_sweep.rs`'s, by the look taken before the comparison, ❌ never one of
//! its own: Locked items, streams, a drop, and the last look at the original are its rules.

use std::path::PathBuf;
use std::sync::Arc;

use cmdr_fs::app_path::{AppPath, AppPathBuf, PathArithmetic as _};
use cmdr_fs::cloud_files::{BytesPlace, DeviceFiles as _, SystemFiles};
use cmdr_fs::entry::FileEntry;
use cmdr_fs::file_identity::{Follow, Sameness};
use cmdr_fs::log_private::LogPrivate;
use cmdr_fs::metadata::{MetadataAsk, MetadataClasses, Xattr};
use cmdr_fs::volume::content_compare::{ContentVerdict, compare_files};
use cmdr_fs::volume::{EntryKind, Volume};

use super::listed_name::label_of;
use super::same_place::is_one_place_right_now;
use crate::both_places::{InBoth, sync_copy};
use crate::brought_before::looks_like_its_copy;
use crate::comparing_progress::ComparingProgress;
use crate::metadata_losses::file_losses;
use crate::mounted_dates::Settled;
use crate::one_file::one_file;
use crate::removal::{Stamp, StillThe};
use crate::state::WriteOperationState;
use crate::wire_paths::local_file;

type Place<'a> = (&'a Arc<dyn Volume>, &'a AppPath);

/// How comparing one pair ended.
pub(super) enum Compared {
    /// They're the same, and the original looked like this before the comparison, for the sweep.
    Same {
        look: Stamp,
        modified_at: Option<u64>,
        /// What the copy's side has no place for, of what the original wears.
        lost: MetadataClasses,
    },
    /// Not the same, or nobody can tell: both stay.
    KeepBoth,
    Stopped,
}

/// Compares `pair`, which is `picked` or in it, whole. The original may go right after a [`Compared::Same`], ❗ with nothing slow in
/// between.
pub(super) async fn compare(
    state: &Arc<WriteOperationState>,
    source: &Arc<dyn Volume>,
    destination: &Arc<dyn Volume>,
    picked: &AppPath,
    pair: &InBoth<AppPathBuf>,
    progress: &ComparingProgress<'_>,
) -> Compared {
    let original = (source, pair.original.as_app_path());
    let copy = (destination, pair.copy.as_app_path());
    let compared = loop {
        progress.catch_up_if_paused();
        if state.stop_or_park_async().await {
            return Compared::Stopped;
        }
        progress.begin(label_of(&pair.original), pair.size);
        match compare_once(state, picked, original, copy, progress).await {
            // From the start: what it had read may be hours old by the time of a Resume.
            Once::Halted => {}
            Once::Ended(compared) => break compared,
        }
    };
    if state.work_stopped() {
        return Compared::Stopped;
    }
    compared
}

enum Once {
    /// A Cancel or a Pause came: the caller asks which.
    Halted,
    Ended(Compared),
}

async fn compare_once(
    state: &Arc<WriteOperationState>,
    picked: &AppPath,
    original: Place<'_>,
    copy: Place<'_>,
    progress: &ComparingProgress<'_>,
) -> Once {
    let keep = |why: &str| {
        log::info!(
            target: "move",
            "in both places: {} stays, {why}",
            LogPrivate::path(original.1)
        );
        Once::Ended(Compared::KeepBoth)
    };
    let (Some(before), Some(copy_before)) = (Look::at(state, original).await, Look::at(state, copy).await) else {
        return keep("one of the two isn't a file on this device that can be looked at");
    };
    let Some(size) = before.entry.size else {
        return keep("its size isn't known");
    };
    if !looks_like_its_copy(&before.entry, &copy_before.entry) {
        return keep("one of the two changed");
    }
    if is_behind_a_link(original, picked).await {
        return keep("it's behind a link to a folder");
    }
    // A cheap look first, ❌ not the one that counts: that comes after the comparison.
    if are_one_node(original, copy).await {
        return keep("both names lead to one file");
    }

    let runtime = state.scope().host().runtime();
    let halt = state.stop_work.child_token();
    let on_bytes = |run: u64| {
        progress.compared(run);
        // A Pause lets go of both files, as it does between a sweep's.
        if state.is_stopping_or_paused() {
            halt.cancel();
        }
    };
    match compare_files(original, copy, size, &runtime, &halt, &on_bytes).await {
        None => return Once::Halted,
        Some(ContentVerdict::Same) => {}
        Some(ContentVerdict::Differs) => return keep("the two differ"),
        Some(ContentVerdict::Unreadable(_)) => return keep("one of the two couldn't be read"),
    }
    let Some(lost) = what_the_copy_cannot_keep(state, original, copy, size).await else {
        return keep("the two wear different tags or attributes, or nobody can tell");
    };
    if let Some(native) = local_file(&**copy.0, copy.1) {
        match runtime.spawn_blocking(move || sync_copy(&native)).await {
            Ok(Ok(())) => {}
            Ok(Err(e)) => {
                log::warn!(
                    target: "write_durability",
                    "in both places: {} stays, its copy isn't proven durable: {e}",
                    LogPrivate::path(original.1)
                );
                return Once::Ended(Compared::KeepBoth);
            }
            Err(_) => return keep("its copy couldn't be synced"),
        }
    }
    if !are_two_files(state, original, copy).await {
        return keep("nothing proves that the two aren't one file");
    }
    // The copy first: the original gets its own last look from the sweep.
    let (Some(copy_now), Some(now)) = (Look::at(state, copy).await, Look::at(state, original).await) else {
        return keep("one of the two can't be looked at any more");
    };
    if !copy_before.is_still(&copy_now) || !before.is_still(&now) {
        return keep("one of the two changed during the comparison");
    }
    if are_one_node(original, copy).await {
        return keep("both names lead to one file");
    }
    // Again: a folder may have turned into a link meanwhile, to where its file was moved.
    if is_behind_a_link(original, picked).await {
        return keep("it's behind a link to a folder now");
    }
    Once::Ended(Compared::Same {
        look: before.stamp,
        modified_at: before.entry.modified_at,
        lost,
    })
}

/// How one side looks right now.
struct Look {
    entry: FileEntry,
    stamp: Stamp,
    /// By the disk itself, on this computer: with the change time, which a save that puts the old date
    /// back still moves.
    on_disk: Option<Stamp>,
}

impl Look {
    /// `None` for anything but a plain file whose bytes a read gets without downloading them.
    async fn at(state: &Arc<WriteOperationState>, (volume, path): Place<'_>) -> Option<Self> {
        if state.settle_date(&**volume, path).await == Settled::Refused {
            return None;
        }
        // The entry, ❌ never what a link leads to.
        if !matches!(volume.entry_kind(path).await, Ok(EntryKind::File)) {
            return None;
        }
        let on_disk = match local_file(&**volume, path) {
            Some(native) => Some(look_on_disk(state, native).await?),
            None => None,
        };
        // ❗ ❌ Never `get_metadata`, which a phone answers from a listing up to five seconds old.
        let entry = volume.fresh_metadata(path).await.ok()?;
        let date = state.date_on_disk(&**volume, path).await;
        let stamp = Stamp::of_source(&**volume, &entry).dated_on_disk(date);
        Some(Self { entry, stamp, on_disk })
    }

    fn is_still(&self, now: &Self) -> bool {
        let on_disk = match (&self.on_disk, &now.on_disk) {
            (Some(before), Some(now)) => before.compare(now) == StillThe::Same,
            (None, None) => true,
            _ => false,
        };
        on_disk && self.stamp.compare(&now.stamp) == StillThe::Same
    }
}

async fn look_on_disk(state: &WriteOperationState, native: PathBuf) -> Option<Stamp> {
    let look = move || {
        let is_here = SystemFiles.place_of(&native) == BytesPlace::OnDevice;
        is_here.then(|| Stamp::of_local(&native).ok()).flatten()
    };
    state.scope().host().runtime().spawn_blocking(look).await.ok()?
}

/// Whether a folder from `picked` down to the one holding the original is anything but a folder. ❗ A move
/// copies what's behind a link to a folder, but nobody picked the files there, so it never takes them
/// (`source_sweep.rs`). One nobody can tell about counts as a link.
async fn is_behind_a_link((volume, original): Place<'_>, picked: &AppPath) -> bool {
    let mut at = original;
    while at != picked {
        let Some(folder) = at.parent() else { return true };
        if !matches!(volume.entry_kind(folder).await, Ok(EntryKind::Directory)) {
            return true;
        }
        at = folder;
    }
    false
}

/// What the original wears that the copy's side has no place for. `None` when it has one and the copy
/// wears something else, or when nobody can tell.
async fn what_the_copy_cannot_keep(
    state: &Arc<WriteOperationState>,
    original: Place<'_>,
    copy: Place<'_>,
    size: u64,
) -> Option<MetadataClasses> {
    let (from, to) = (original.0.metadata_caps(), copy.0.metadata_caps());
    let ask = MetadataAsk::for_copy(from, to);
    let natives = (local_file(&**original.0, original.1), local_file(&**copy.0, copy.1));
    // Two files on this computer are asked themselves.
    let asks_the_streams = !matches!(natives, (Some(_), Some(_))) && ask.values.contains(MetadataClasses::XATTRS);
    if let (Some(ours), Some(theirs)) = natives {
        let state = Arc::clone(state);
        let runtime = state.scope().host().runtime();
        let same = runtime.spawn_blocking(move || {
            crate::local_disk::wears_what_its_copy_does(&ours, &theirs, &|| state.work_stopped())
        });
        if !same.await.unwrap_or(false) {
            return None;
        }
    }
    if !asks_the_streams && ask.outline.is_empty() {
        return Some(MetadataClasses::NONE);
    }
    let mut stream = original
        .0
        .open_read_stream_for_copy(original.1, Some(size), ask)
        .await
        .ok()?;
    let lost = file_losses(&**original.0, &**copy.0, &*stream);
    let ours = stream.metadata(ask.values).xattrs;
    stream.cancel_and_release().await;
    if asks_the_streams && !crate::local_disk::say_the_same(&ours, &xattrs_of(copy, size).await?) {
        return None;
    }
    Some(lost)
}

/// The attributes the file at `place` wears. `None` when its volume can't say.
async fn xattrs_of((volume, path): Place<'_>, size: u64) -> Option<Vec<Xattr>> {
    let ask = MetadataAsk {
        values: MetadataClasses::XATTRS,
        outline: MetadataClasses::NONE,
    };
    if !volume.metadata_caps().reports.contains(MetadataClasses::XATTRS) {
        return None;
    }
    let mut stream = volume.open_read_stream_for_copy(path, Some(size), ask).await.ok()?;
    let xattrs = stream.metadata(ask.values).xattrs;
    stream.cancel_and_release().await;
    Some(xattrs)
}

/// Whether the two are known to be one node: one file, or two names of it (a hard link), where the copy
/// is no second copy either.
async fn are_one_node(original: Place<'_>, copy: Place<'_>) -> bool {
    let nodes = tokio::join!(original.0.node_identity(original.1), copy.0.node_identity(copy.1));
    if matches!(nodes, (Ok(Some(a)), Ok(Some(b))) if a == b) {
        return true;
    }
    // A server follows a link nobody sees (Samba), and names the file it leads to.
    let reached = tokio::join!(original.0.reached_node(original.1), copy.0.reached_node(copy.1));
    matches!(reached, (Some(a), Some(b)) if a == b)
}

/// Whether deleting the original leaves the copy: two files on this computer's disks or within one
/// connection to a server, or two folders, asked right now by a scratch file. ❗ A folder on the way may
/// be a link to the other one since the move began.
async fn are_two_files(state: &Arc<WriteOperationState>, original: Place<'_>, copy: Place<'_>) -> bool {
    let runtime = state.scope().host().runtime();
    let (a, b) = ((&**original.0, original.1), (&**copy.0, copy.1));
    // Links followed: a link on the way, or at the copy, has to come out as the one file it leads to.
    match one_file(runtime, a, b, Follow::Links).await {
        Sameness::Same => false,
        Sameness::Different => true,
        Sameness::Unknown => is_one_place_right_now(state, original, copy).await == Some(false),
    }
}

#[cfg(test)]
#[path = "both_places_tests.rs"]
mod tests;
