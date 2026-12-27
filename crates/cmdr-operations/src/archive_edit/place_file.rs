//! Places one LOCAL file on a server or phone, whole: uploaded under a temp name beside the
//! destination, then landed in one swap, with a dropped connection waited for at every step.
//!
//! A volume that publishes every write whole (an object store) stages nothing: `place_whole.rs`.
//!
//! Two callers: a remote zip edit's commit (`remote.rs`), and a save of a file edited in the
//! person's own app (`../save_back.rs`). The landing is the staged write's
//! (`../transfer/staged_write_landing.rs`), ❌ never a swap of this module's own.

use cmdr_fs::app_path::AppPath;
use std::path::Path;
use std::sync::Arc;

use super::super::journal;
use super::super::state::WriteOperationState;
use super::super::transfer::StagedWrite;
use super::super::transfer::interrupted_landing::holds_the_source;
use super::super::transfer::original_look::OriginalLook;
use super::super::transfer::retry::WaitBudget;
use super::super::transfer::staged_write::announce_app_on;
use super::super::transfer::staged_write::{LandingError, LandingSource, Resumed};
use super::super::transfer::volume::PathRole;
use super::super::transfer::volume_outage::{
    OutageEnd, StartedOn, last_look, lost_connection, run_again, wait_to_run_again,
};
use super::super::types::WriteOperationError;
use super::edit_error::{EditError, access_would_change, changed_meanwhile};
use super::outage_wait::{Next, StepError, clear_stage, first_or_again, landing_failure, wait_out};
use super::place_whole::place_whole;
use super::placing::{
    Access, DOS_KEPT, DressedStream, Lands, Placed, RemoteCommitProgress, RemoteProgressObserver, StagedFile, Upload,
    Wears, hear, io_op, open_to_no_new_group,
};
use super::remote_tail::{TailJob, TailUpload, can_commit_lean, upload_tail};
use cmdr_fs::metadata::{AttributeRefusal, AttributeState, OwnerIds};
use cmdr_fs::volume::{
    GivenAccess, NotPublished, StreamLength, StreamWriteProgress, Unsure, Volume, VolumeError, VolumeId,
};

/// Durably places a LOCAL file at a REMOTE path: stream the local file to a
/// `.cmdr-tmp-<uuid>` sibling, then swap it into place. The remote target keeps its
/// old bytes until the swap, so a cancel/fault before the swap leaves it untouched
/// with no torn file.
///
/// Answers what landed when [`Upload::wears`] asked for it.
///
/// A dropped share is waited for: an upload it cut off runs again from the local
/// file, and a swap step it cut off is settled against the local file once the
/// share is back ([`swap_into_place`]). One outage cap covers both, as for one
/// file of a copy.
pub(crate) async fn place_local_file(
    parent: &Arc<dyn Volume>,
    parent_volume_id: &VolumeId,
    upload: Upload<'_>,
    remote_path: &AppPath,
    state: &Arc<WriteOperationState>,
    progress: Option<&RemoteProgressObserver>,
) -> Result<Placed, EditError> {
    let local_file = upload.local_file;
    // Tried once, on the first attempt: a decline, a cut-off swap, or an
    // outage uploads the whole archive, with its outage waits.
    let mut lean = upload.lean.filter(|_| can_commit_lean(parent.as_ref()));
    let size = cmdr_fs::disk::metadata(local_file)
        .map_err(|e| io_op(&crate::wire_paths::engine_text(local_file), &e.to_string()))?
        .len();
    // The working copy as the local volume below addresses it: its native path, read at
    // the native row door (the OS spelled it, so its text is kept as given).
    let local_app = crate::wire_paths::os_reported(local_file).ok_or_else(|| {
        io_op(
            &crate::wire_paths::engine_text(local_file),
            "the working copy has no path the local disk reads",
        )
    })?;
    // A `LocalVolume` gives us a streaming reader over the local working file
    // (the same primitive the cross-volume copy engine uses for a local source),
    // and is what a settled swap compares the remote archive against.
    let local: Arc<dyn Volume> =
        crate::local_disk::folder_volume("archive-upload", "/", state.scope().host().volume_host().clone());
    let source = LandingSource {
        volume: &local,
        path: &local_app,
    };
    if parent.publishes_writes_whole() {
        return place_whole(parent, &upload, source, size, remote_path, state, progress).await;
    }
    let volumes = [parent];
    let budget = WaitBudget::new();
    let mut access = match parent.has_access_lists() {
        true => Access::Of(upload.access_of),
        false => Access::OfItsPlace,
    };
    loop {
        if state.intent().is_cancelled() {
            return Err(EditError::Cancelled);
        }
        // A fresh uuid each attempt, so a leftover from a crashed prior edit (an
        // abandoned upload; the original is intact) is never mistaken for this one.
        let target = announce_app_on(state.scope().host(), parent.as_ref(), remote_path);
        let mut staged = match upload.lands {
            Lands::OverOriginal(look) => {
                StagedWrite::begin_over_original(state, parent.as_ref(), target, parent_volume_id).only_over(look)
            }
            Lands::OnAFreeName => StagedWrite::begin_on_a_free_name(state, parent.as_ref(), target, parent_volume_id),
        };
        let mut placed;
        let started_on = StartedOn::now(&volumes);
        if let Some(rewrite) = lean.take() {
            let job = TailJob {
                parent,
                staged: &staged,
                archive_path: remote_path,
                working: local_file,
                rewrite,
                access,
                state,
                progress,
            };
            match Box::pin(upload_tail(&job)).await {
                TailUpload::Uploaded(given) => {
                    let wears = upload.wears.as_ref();
                    match make_ready(parent.as_ref(), &staged, wears, given, access, remote_path).await {
                        Ok(staged_file) => placed = staged_file,
                        // The whole upload does it again, with its outage waits.
                        Err(_) => {
                            staged.abandon(parent).await;
                            continue;
                        }
                    }
                }
                TailUpload::Cancelled => {
                    staged.abandon(parent).await;
                    return Err(EditError::Cancelled);
                }
                TailUpload::Declined => {
                    staged.abandon(parent).await;
                    // Asked before a whole archive uploads for nothing. A stat that fails
                    // says nothing yet: the swap asks again.
                    let now = parent.fresh_metadata(remote_path).await;
                    if let (Ok(now), Lands::OverOriginal(look)) = (now, upload.lands)
                        && !look.is_still(&now)
                    {
                        return Err(changed_meanwhile(remote_path));
                    }
                    continue;
                }
            }
        } else {
            let uploading = async {
                let given = Box::pin(upload_file(
                    parent,
                    &local,
                    (local_file, &local_app),
                    size,
                    &staged,
                    remote_path,
                    state,
                    (upload.wears.as_ref(), access),
                    progress,
                ))
                .await?;
                let wears = upload.wears.as_ref();
                make_ready(parent.as_ref(), &staged, wears, given, access, remote_path).await
            };
            match first_or_again(state, &budget, uploading).await? {
                Ok(staged_file) => placed = staged_file,
                // The person asked for a copy beside a file whose access the server can't give it,
                // maybe right after it was refused over that file: they get it, and hear of this.
                Err(StepError::Ended(EditError::Op(WriteOperationError::ArchiveAccessWouldChange { .. })))
                    if matches!(upload.lands, Lands::OnAFreeName) =>
                {
                    staged.abandon(parent).await;
                    access = Access::GivenUp;
                    continue;
                }
                Err(failed) => {
                    let next = wait_out(state, failed, &volumes, &started_on, &budget, remote_path).await;
                    // The partial upload goes once the share can take the delete, so
                    // after the wait; one it can't take stays recorded for the sweep.
                    clear_stage(state, staged, parent, &next).await;
                    match next {
                        Next::Again => continue,
                        Next::Stop(ended) => return Err(ended),
                    }
                }
            }
        }
        // A user can cancel while the backend closes the completed upload, after
        // its final progress callback but before publication. The temp is ours;
        // remove it and leave the target untouched instead of turning that cancel
        // into a successful swap.
        if state.intent().is_cancelled() {
            staged.abandon(parent).await;
            return Err(EditError::Cancelled);
        }
        if let Some(reason) = upload.note {
            journal::note_not_rollbackable(state.scope(), reason);
        }
        if let Placed::AsAsked(placed) = &placed {
            staged.looked_at(placed.look);
        }
        let swapping = Box::pin(swap_into_place(
            parent,
            staged,
            size,
            source,
            remote_path,
            state,
            &budget,
        ));
        match swapping.await {
            Swapped::Landed => {
                // A zip edit, the one upload with a note, keeps no look for a next save: no round trip for that.
                if let Placed::AsAsked(staged) = &mut placed
                    && (upload.note.is_none() || staged.look.names_a_version())
                {
                    staged.look = look_where_it_landed(parent, remote_path, staged.look, source, size, state).await;
                }
                return Ok(placed);
            }
            Swapped::UploadAgain => continue,
            Swapped::Ended(ended) => return Err(ended),
        }
    }
}

/// Uploads the local file to the staged write's temp via
/// `write_from_stream` (streamed, never whole-buffered), or
/// `write_giving_access` where the temp gets another file's access first. The
/// caller abandons the staged write on any failure, which removes the partial.
#[allow(
    clippy::too_many_arguments,
    reason = "one upload: both ends, the staged write, its size, the path it reports, and its progress"
)]
async fn upload_file(
    parent: &Arc<dyn Volume>,
    local: &Arc<dyn Volume>,
    (local_working, local_app): (&Path, &AppPath),
    size: u64,
    staged: &StagedWrite,
    remote_path: &AppPath,
    state: &Arc<WriteOperationState>,
    (wears, access): (Option<&Wears>, Access<'_>),
    progress_observer: Option<&RemoteProgressObserver>,
) -> Result<GivenAccess, StepError> {
    let mut stream = local
        .open_read_stream(local_app)
        .await
        .map_err(|e| StepError::Ended(io_op(&crate::wire_paths::engine_text(local_working), &e.to_string())))?;

    if let Some(wears) = wears {
        stream = DressedStream::over(stream, wears.while_uploading(), state);
    }

    if let Some(observer) = progress_observer {
        observer(RemoteCommitProgress::Transferring {
            bytes_done: 0,
            bytes_total: size,
        });
    }
    let progress = |progress: StreamWriteProgress| hear(progress, size, state, progress_observer);

    let (temp, mode, length) = (staged.target_app(), staged.write_mode(), StreamLength::Known(size));
    let written = match access {
        Access::Of(other) => {
            parent
                .write_giving_access(temp, mode, other, length, stream, &progress)
                .await
        }
        Access::OfItsPlace | Access::GivenUp => parent
            .write_from_stream(temp, mode, length, stream, &progress)
            .await
            .map(|_| access.without_asking())
            .map_err(NotPublished::from),
    };
    let written = match written {
        // The upload's device barrier before the swap trusts it
        // (`Volume::flush_writes`; nothing on a remote backend).
        Ok(given) => parent.flush_writes().await.map(|_| given).map_err(NotPublished::from),
        Err(err) => Err(err),
    };
    match written {
        Ok(given) => {
            if let Some(observer) = progress_observer {
                observer(RemoteCommitProgress::Finishing);
            }
            Ok(given)
        }
        Err(_) if state.intent().is_cancelled() => Err(StepError::Ended(EditError::Cancelled)),
        Err(why) => Err(not_published(why, remote_path)),
    }
}

/// What the swap came to.
enum Swapped {
    /// The new file is at its name.
    Landed,
    /// Nothing proves the swap landed and no whole temp is left to land: upload
    /// the local copy again.
    UploadAgain,
    Ended(EditError),
}

/// Lands the uploaded temp on its name, the ONLY step that changes a remote
/// original: the staged write's swap landing.
///
/// A step the transport cut off waits for the share, then settles what the
/// server did (`CutOffLanding::resume`, the bytes compared against the local
/// copy, `source`) and lands what's left. A wait that ends without the share
/// gives the landing up under the refusal rules: from the delete on, the temp
/// is rescued out of temp space or kept recorded as a landing, ❌ never thrown
/// away.
async fn swap_into_place(
    parent: &Arc<dyn Volume>,
    staged: StagedWrite,
    size: u64,
    source: LandingSource<'_>,
    remote_path: &AppPath,
    state: &Arc<WriteOperationState>,
    budget: &WaitBudget,
) -> Swapped {
    let volumes = [parent];
    let mut started_on = StartedOn::now(&volumes);
    let mut cut_off = match Box::pin(staged.commit(parent, size)).await {
        Ok(()) => return Swapped::Landed,
        Err(LandingError::Failed(failure)) => return Swapped::Ended(landing_failure(remote_path, failure, None)),
        Err(LandingError::CutOff(cut_off)) => cut_off,
    };
    loop {
        let ended = wait_to_run_again(state, &volumes, cut_off.error(), &volumes, &started_on, budget).await;
        if ended != OutageEnd::Back {
            let lost = lost_connection(ended, cut_off.error(), &volumes);
            // Dropped, what's in the balance stays recorded for the share's next arrival.
            let unanswered = cut_off.error().clone();
            let given_up = last_look(state, ended, Box::pin(cut_off.give_up(parent))).await;
            return match given_up.unwrap_or_else(|| Err(unanswered.into())) {
                Ok(()) => Swapped::Landed,
                Err(_) if ended == OutageEnd::Cancelled => Swapped::Ended(EditError::Cancelled),
                Err(failure) => Swapped::Ended(landing_failure(remote_path, failure, lost)),
            };
        }
        started_on = StartedOn::now(&volumes);
        let resumed = run_again(state, Box::pin(cut_off.resume(parent, Some(source)))).await;
        match resumed.unwrap_or(Resumed::Stopped) {
            Resumed::Landed => return Swapped::Landed,
            Resumed::RunAgain(_) => return Swapped::UploadAgain,
            Resumed::Failed(failure) => return Swapped::Ended(landing_failure(remote_path, failure, None)),
            Resumed::Stopped => return Swapped::Ended(EditError::Cancelled),
            Resumed::CutOff(again) => cut_off = again,
        }
    }
}

/// The look of the file that just landed at `remote_path`, for the next save to go over: the one it
/// had under its temp name, `staged`, which a rename carries over.
///
/// Except a version some servers make from the path (a WebDAV ETag), and the date where a server counts
/// the rename as a change: then every later save would read as a conflict. A file there that differs in
/// those alone is ours, or somebody's save of the same size, so ❗ only our bytes prove it. No proof keeps
/// `staged`: at worst a conflict too many.
async fn look_where_it_landed(
    parent: &Arc<dyn Volume>,
    remote_path: &AppPath,
    staged: OriginalLook,
    source: LandingSource<'_>,
    size: u64,
    state: &Arc<WriteOperationState>,
) -> OriginalLook {
    let looked = async || parent.fresh_metadata(remote_path).await.ok();
    let Some(now) = looked().await else { return staged };
    let is_likely_ours = staged.is_still_but_for_its_version(&now) || staged.is_still_but_for_its_date(&now);
    if staged.is_still(&now) || !is_likely_ours {
        return staged;
    }
    let ours = holds_the_source(source.volume, source.path, size, parent, remote_path, &state.stop_work).await;
    let look = OriginalLook::of(&now).wearing(staged.mode());
    match (ours, looked().await) {
        (Ok(true), Some(after)) if look.is_still(&after) => look,
        _ => staged,
    }
}

/// The last of the uploaded temp before it lands: what it wears ([`dress`]), and the access its
/// original has by now.
///
/// ❗ The access is asked about again, however long the upload took: somebody may have locked the
/// original down meanwhile, and the landing would undo that. What can still slip in is a change
/// between this answer and the rename, with the swap's last look at the original in between.
async fn make_ready(
    parent: &dyn Volume,
    staged: &StagedWrite,
    wears: Option<&Wears>,
    given: GivenAccess,
    access: Access<'_>,
    remote_path: &AppPath,
) -> Result<Placed, StepError> {
    let dressed = match wears {
        Some(wears) => Some(dress(parent, staged, wears, given, remote_path).await?),
        None => None,
    };
    let given = match access {
        Access::Of(other) => {
            let renewed = parent.renew_access(staged.target_app(), other).await;
            renewed.map_err(|why| not_published(why, remote_path))?
        }
        Access::OfItsPlace | Access::GivenUp => given,
    };
    Ok(match dressed {
        Some(dressed) => Placed::AsAsked(Box::new(StagedFile {
            unsure: Unsure {
                access: given.unsure,
                ..dressed.unsure
            },
            changed_hands: given.changed_hands,
            ..dressed
        })),
        None => Placed::Unasked(given),
    })
}

fn not_published(why: NotPublished, remote_path: &AppPath) -> StepError {
    match why {
        NotPublished::AccessWouldChange => StepError::Ended(access_would_change(remote_path)),
        // The temp's name is ours alone.
        NotPublished::NotThatFile => StepError::Ended(changed_meanwhile(remote_path)),
        NotPublished::Volume(error) => StepError::at(remote_path, PathRole::Destination, error),
    }
}

/// Puts the mode and the DOS attributes the file lands with on the uploaded temp, where the upload
/// itself left others (a backend folds what a copy carries under the person's umask,
/// `routed_mode`; an edited file keeps the mode it has), gives it back to who it belonged to, as far as the server lets this
/// account, and reads what's about to land.
///
/// ❗ Before the landing, so the file never wears its real name with the wrong ones. A server that
/// won't change them still takes the file, unless that would show it to people its original hid it
/// from.
async fn dress(
    parent: &dyn Volume,
    staged: &StagedWrite,
    wears: &Wears,
    given: GivenAccess,
    remote_path: &AppPath,
) -> Result<StagedFile, StepError> {
    let fault = |error: VolumeError| StepError::at(remote_path, PathRole::Destination, error);
    let temp = staged.target_app();
    let mut attributes = match parent.read_attributes(temp).await {
        Ok(state) => Some(state),
        Err(VolumeError::NotSupported) => None,
        Err(error) => return Err(fault(error)),
    };
    // Before the mode: a server may take bits off a file that changes hands.
    if let (Some(owner), Some(now)) = (wears.owner, attributes)
        && now.owner.is_some_and(|now| now != owner)
    {
        match parent.write_owner(temp, owner).await {
            Ok(written) => attributes = Some(written),
            Err(error) if error.transport_fault().is_some() => return Err(fault(error)),
            // The save says it changed hands.
            Err(_) => {}
        }
    }
    // ❗ In another group, the group's own bits would show it to people its original hid it from.
    let group = |owner: Option<OwnerIds>| owner.map(|owner| owner.group);
    let now_in = attributes.and_then(|now| group(now.owner));
    let changed_groups = now_in.is_some() && wears.owner.is_some() && now_in != group(wears.owner);
    let mode = match changed_groups {
        true => wears.mode.map(open_to_no_new_group),
        false => wears.mode,
    };
    // A server without modes, or without DOS attributes, has nothing of that kind to change.
    let wanted = attributes.map(|now| AttributeState {
        mode: now.mode.map(|landed| mode.unwrap_or(landed)),
        dos: now.dos.without(DOS_KEPT).union(wears.dos.intersection(DOS_KEPT)),
        ..now
    });
    if let (Some(target), Some(now)) = (wanted, attributes)
        && !target.same_attributes(&now)
    {
        // The bits the temp shows that the file mustn't.
        let shows = now.mode.unwrap_or(0) & !target.mode.unwrap_or(0) & 0o077;
        match parent.write_attributes(temp, &target).await {
            Ok(written) => attributes = Some(written),
            Err(refused) => match refused.refusal {
                AttributeRefusal::Volume(error) if error.transport_fault().is_some() => return Err(fault(error)),
                AttributeRefusal::Volume(error) if shows != 0 => return Err(fault(error)),
                AttributeRefusal::Volume(_) => {}
                // Somebody put another item at our temp's name.
                AttributeRefusal::Link | AttributeRefusal::NotTheScannedItem => {
                    return Err(StepError::Ended(changed_meanwhile(remote_path)));
                }
            },
        }
    }
    let entry = parent.fresh_metadata(temp).await.map_err(fault)?;
    Ok(StagedFile {
        look: OriginalLook::of(&entry).wearing(attributes.and_then(|now| now.mode)),
        attributes,
        unsure: Unsure {
            access: given.unsure,
            tags: false,
        },
        changed_hands: given.changed_hands,
    })
}
