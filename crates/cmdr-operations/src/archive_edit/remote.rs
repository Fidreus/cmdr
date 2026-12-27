//! Remote zip edits: pull the `.zip` local, edit it with the SAME local
//! [`ArchiveMutator`](cmdr_archive::mutator), upload the result under a remote
//! temp name, then swap it into place.
//!
//! ## Why pull-local
//!
//! The `zip` crate's `raw_copy_file` (retained entries copied verbatim, no
//! recompress) needs a `Read + Seek` source, which async ranged reads can't give
//! it. So a remote edit downloads the old archive to a LOCAL temp, runs the
//! ordinary local mutator against it, and uploads the whole rewritten file. The
//! pull is the honest cost (O(archive) network). An edit that only added
//! uploads just its tail over a server-side copy of the original instead of the
//! whole archive (`remote_tail.rs`).
//!
//! ## Data-safety contract (the whole point of this module)
//!
//! The remote ORIGINAL is byte-for-byte untouched until the very last swap:
//!
//! - **Pull** reads the remote `.zip`; it writes nothing remote.
//! - **Apply** rewrites only the LOCAL temp (the mutator's own temp+rename).
//! - **Upload** streams the edited temp to a NEW remote name
//!   (`foo.zip.cmdr-tmp-<uuid>`); the original keeps its name and bytes.
//! - **Swap** (`place_file.rs`, with the upload) is the only step that changes the original. It's a staged
//!   write's swap landing (`StagedWrite::begin_over_original`, the copy
//!   engine's file→file Overwrite): delete the original, then rename the temp
//!   into place, ❌ never a rename onto a live name (MTP would DUPLICATE). From
//!   the delete on, the uploaded temp may be the only copy, so it's recorded as
//!   a landing first and ❌ never thrown away: a failed rename rescues it out of
//!   temp space, and a crash leaves it for the sweep that finishes the landing.
//!
//! **The swap replaces only the zip that was pulled** ([`OriginalLook`]): one
//! somebody saved, moved, or deleted meanwhile stays, and the edit ends with
//! `ArchiveChangedMeanwhile`. `DETAILS.md` § "Another app saves the zip during an
//! edit".
//!
//! **A dropped share is waited for** (`transfer/volume_outage.rs`), at every
//! step: the pull runs again, the upload runs again from the local copy, and a
//! swap step the transport cut off settles what the server did once the share
//! is back (`CutOffLanding`), comparing the archive against the local copy.
//! A wait that gives up says "Lost the connection to {server}".
//!
//! A cancel at ANY point before the swap's delete leaves the remote original
//! intact (the local temp and any partial remote temp are cleaned up). Pinned by
//! `remote_tests` and `remote_outage_tests`.

use cmdr_fs::app_path::{AppName, AppPath, AppPathBuf, PathArithmetic};
use std::path::Path;
use std::sync::Arc;
use std::time::{Duration, UNIX_EPOCH};

#[cfg(not(target_family = "wasm"))]
use tokio::io::AsyncWriteExt;

use super::super::in_flight_temps;
use super::super::scratch_dir::ScratchDir;
use super::super::state::WriteOperationState;
use super::super::transfer::original_look::OriginalLook;
use super::super::transfer::volume::{ListedName, PathRole, label_of};
use super::super::types::WriteOperationError;
use super::edit_error::{EditError, access_would_change, changed_meanwhile};
use super::outage_wait::{StepError, rerun_through_outages};
use super::place_file::place_local_file;
use super::placing::{Lands, Placed, Upload, Wears, carried_by, io_op, say_if_unsure};
use super::remote_tail::{RemoteCommit, ZipLanded};
use cmdr_fs::ignore_poison::IgnorePoison;
use cmdr_fs::log_error::LogError;
use cmdr_fs::log_private::LogPrivate;
use cmdr_fs::metadata::{AttributeState, CarriedMetadata};
use cmdr_fs::volume::{Unsure, Volume, VolumeError, VolumeId};
use cmdr_operation_log::types::NotRollbackableReason;

/// `foo.zip` uploads as the same-directory sibling `foo.zip.cmdr-tmp-<uuid>`, the
/// app-wide scratch name (shortened when it wouldn't fit), minted by the staged
/// write. The same module names the prefix that matches stale leftovers, so the
/// two can't drift.
use cmdr_fs::staging::temp_sibling_prefix;

/// The minimum age a remote `<archive>.cmdr-tmp-*` leftover must reach before the
/// next edit of the same archive reaps it. Deliberately generous: unlike the LOCAL
/// reap (edits of one archive serialize on the parent lane, so any local leftover
/// is always an abandoned build), a remote share is multi-machine, so a temp with
/// this exact shape may be a LIVE upload from another Cmdr instance mid-flight. The
/// threshold must comfortably exceed the longest plausible single-archive upload
/// (tens of GB over a slow link still finishes in well under a day) plus clock skew
/// between this machine and the remote's mtime clock (SMB reports server mtime, MTP
/// the device's). A leftover is harmless while it waits (the original is intact and
/// the temp holds the fully-uploaded NEW bytes), so erring long costs almost
/// nothing; erring short risks deleting a legitimate in-flight upload. See the
/// module docs and `archive_edit/DETAILS.md` § "Remote edit".
const REMOTE_TEMP_REAP_MIN_AGE: Duration = Duration::from_secs(24 * 60 * 60);

/// Runs a local plan+apply closure against a REMOTE archive by pulling it to a
/// local temp first and uploading+swapping after. `plan_and_apply` is exactly the
/// closure the local path runs (it plans against, and mutates, the path it's
/// given) — here it's handed the LOCAL working copy, so planning reads the pulled
/// bytes and the mutator rewrites the pulled file.
///
/// The closure runs on the blocking pool (it decompresses/compresses/fsyncs); the
/// pull, upload, and swap are async I/O against the parent volume.
///
/// `parent_volume_id` is the parent's registered id: the swap records its temp
/// in that volume's path space (`StagedWrite::begin_over_original`), which is
/// what keeps a swap a crash or an outage cut off finishable by the volume's
/// next sweep.
///
/// `pub(crate)` so the live-SMB and MTP integration suites can drive it directly
/// against a real remote volume.
pub async fn pull_apply_upload_swap<T, F>(
    parent: Arc<dyn Volume>,
    parent_volume_id: &VolumeId,
    archive_path: AppPathBuf,
    state: Arc<WriteOperationState>,
    commit: RemoteCommit,
    plan_and_apply: F,
) -> Result<T, EditError>
where
    F: FnOnce(&Path) -> Result<T, EditError> + Send + 'static,
    T: Send + 'static,
{
    if state.intent().is_cancelled() {
        return Err(EditError::Cancelled);
    }
    // The edit rewrites the archive in place and no undo can reverse that
    // (`ZipEditUnsupported`, noted below at the swap). An operation told it's fully
    // rollbackable refuses here, before it pulls a byte, so it has done nothing beyond undo.
    if state.requires_rollbackable() {
        return Err(EditError::Op(WriteOperationError::DestinationExists {
            path: archive_path.wire().into_owned(),
        }));
    }

    // Reap any stale upload temp left on the remote by a prior crash between an
    // upload and its swap. Mirrors the local mutator's start-of-edit sibling reap,
    // but age-gated (see `reap_remote_temps`). Best-effort and non-blocking: it
    // never fails or delays the edit.
    reap_remote_temps(&state, parent.as_ref(), parent_volume_id, &archive_path).await;

    // A private local scratch dir; its `Drop` removes the working copy however we
    // leave this function (success, error, or cancel).
    let scratch = ScratchDir::new("cmdr-remote-archive-edit").map_err(|e| io_op("scratch dir", &e.to_string()))?;
    // allowed-std-join: the local scratch dir
    let working = scratch.path().join("archive.zip");

    // 1) Pull the remote `.zip` to the local working copy (streamed, cancelable).
    //    A read, so a dropped share is waited for and the pull runs again.
    let pulled = rerun_through_outages(&state, &[&parent], &archive_path, || {
        pull_the_zip_as_it_is(parent.as_ref(), &archive_path, &working, commit.since, &state)
    })
    .await?;

    // 2) Plan + apply on the local working copy. The mutator's temp+rename commits
    //    the edit onto `working`; a cancel/fault leaves `working` as the pulled
    //    original (its own temp abandoned) — nothing remote has changed yet.
    let working_for_blocking = working.clone();
    let applying = state
        .scope()
        .host()
        .runtime()
        .spawn_blocking(move || plan_and_apply(&working_for_blocking));
    let value = match applying.await {
        Ok(result) => result?,
        Err(join) => return Err(io_op(&crate::wire_paths::engine_text(&working), &join.to_string())),
    };

    if state.intent().is_cancelled() {
        return Err(EditError::Cancelled);
    }

    // An edit that changed nothing has nothing to upload: the original stays as it is.
    // Originals that go because the zip has them ask it once more, as a swap would.
    if commit.landed.is_unchanged() {
        if commit.landed.lets_originals_go() {
            rerun_through_outages(&state, &[&parent], &archive_path, || {
                refuse_unless_still(parent.as_ref(), &archive_path, pulled)
            })
            .await?;
        }
        return Ok(value);
    }

    // The new zip is as open to others as the old one was. Without this it took the
    // server's default, which showed a private zip to everyone on the server.
    // A share's hidden mark, creation date, and Finder tags come along too.
    let (wore, carried, unread) = rerun_through_outages(&state, &[&parent], &archive_path, || async {
        let fault = |e| StepError::at(&archive_path, PathRole::Source, e);
        let wore = match parent.read_attributes(&archive_path).await {
            Ok(wore) => wore,
            Err(e) if e.transport_fault().is_some() => return Err(fault(e)),
            // The new one wears what any new file does there, and where it has an access list too,
            // that's what says who may open it.
            Err(error) => {
                let is_unsure = !matches!(error, VolumeError::NotSupported) && !parent.has_access_lists();
                return Ok((
                    None,
                    CarriedMetadata::default(),
                    Unsure {
                        access: is_unsure,
                        tags: false,
                    },
                ));
            }
        };
        match carried_by(parent.as_ref(), &archive_path, pulled.size()).await {
            Ok(carried) => Ok((Some(wore), carried, Unsure::default())),
            Err(e) if e.transport_fault().is_some() => Err(fault(e)),
            Err(_) => Ok((
                Some(wore),
                CarriedMetadata::default(),
                Unsure {
                    access: false,
                    tags: true,
                },
            )),
        }
    })
    .await?;

    // 3+4) Upload the edited local copy under a remote TEMP name, then swap it into
    //       place — the only step that touches the original. See `place_local_file`.
    //       An edit that only added uploads just its tail over a server-side copy
    //       of the original (`remote_tail.rs`).
    let upload = Upload {
        local_file: &working,
        lean: commit.landed.lean_append(),
        lands: Lands::OverOriginal(pulled),
        // An archive edit is never rollbackable, for its own reason. Noted
        // first, it's the one the journal keeps: the swap's delete of the
        // original notes `Overwrote`, which would word the refusal as a copy's.
        note: Some(NotRollbackableReason::ZipEditUnsupported),
        wears: wore.map(|wore| Wears {
            mode: wore.mode.map(|mode| mode & 0o777),
            owner: wore.owner,
            dos: wore.dos,
            carried,
        }),
        access_of: &archive_path,
    };
    let placed = Box::pin(place_local_file(
        &parent,
        parent_volume_id,
        upload,
        &archive_path,
        &state,
        commit.progress.as_ref(),
    ))
    .await?;
    let (attributes, changed_hands, unsure) = match placed {
        Placed::AsAsked(staged) => (staged.attributes, staged.changed_hands, staged.unsure),
        Placed::Unasked(given) => {
            let unsure = Unsure {
                access: given.unsure,
                tags: false,
            };
            (None, given.changed_hands, unsure)
        }
        Placed::AccessWouldChange => return Err(access_would_change(&archive_path)),
    };
    let unsure = Unsure {
        access: unsure.access || unread.access,
        tags: unsure.tags || unread.tags,
    };
    let owner = |state: Option<AttributeState>| state.and_then(|state| state.owner);
    let (had, has) = (owner(wore), owner(attributes));
    match &commit.zip_landed {
        Some(landed) => {
            *landed.lock_ignore_poison() = ZipLanded {
                changed_hands: changed_hands || (had.is_some() && has.is_some() && had != has),
                unsure,
            };
        }
        None => say_if_unsure(&state, parent.as_ref(), &archive_path, unsure),
    }
    Ok(value)
}

/// Pulls the archive, with how it looked: before the first byte and after the
/// last, so a copy half old and half new is never edited. `since`: how it looked
/// to a step before this edit that the edit relies on.
async fn pull_the_zip_as_it_is(
    parent: &dyn Volume,
    remote_path: &AppPath,
    local_working: &Path,
    since: Option<OriginalLook>,
    state: &WriteOperationState,
) -> Result<OriginalLook, StepError> {
    // ❗ Fresh: a phone's `get_metadata` can be five seconds old, and would hide somebody's save.
    let before = parent.fresh_metadata(remote_path).await;
    let before = before.map_err(|e| StepError::at(remote_path, PathRole::Source, e))?;
    let look = OriginalLook::of(&before);
    if since.is_some_and(|since| !since.is_still(&before)) {
        return Err(StepError::Ended(changed_meanwhile(remote_path)));
    }
    let holds = pull_archive(parent, remote_path, local_working, state).await?;
    refuse_unless_still(parent, remote_path, look).await?;
    Ok(look.holding(holds))
}

/// One stat of the archive: refuses when it isn't provably the one `look` describes.
async fn refuse_unless_still(parent: &dyn Volume, remote_path: &AppPath, look: OriginalLook) -> Result<(), StepError> {
    match parent.fresh_metadata(remote_path).await {
        Ok(now) if look.is_still(&now) => Ok(()),
        Ok(_) | Err(VolumeError::NotFound(_)) => Err(StepError::Ended(changed_meanwhile(remote_path))),
        Err(e) => Err(StepError::at(remote_path, PathRole::Source, e)),
    }
}

/// Streams the remote `.zip` to a local file, checking cancel between chunks.
/// Nothing remote is written. `fsync`s the local copy so the subsequent parse
/// sees complete bytes even under memory pressure. Truncates the local file
/// first, so a pull that runs again after an outage starts clean. Answers the BLAKE3 hash of what it pulled.
#[cfg(not(target_family = "wasm"))]
async fn pull_archive(
    parent: &dyn Volume,
    remote_path: &AppPath,
    local_working: &Path,
    state: &WriteOperationState,
) -> Result<[u8; 32], StepError> {
    let local_error =
        |e: std::io::Error| StepError::Ended(io_op(&crate::wire_paths::engine_text(local_working), &e.to_string()));
    let remote_error = |e: VolumeError| StepError::at(remote_path, PathRole::Source, e);
    let mut stream = parent.open_read_stream(remote_path).await.map_err(remote_error)?;
    let mut file = tokio::fs::File::create(local_working).await.map_err(local_error)?;

    let mut hasher = blake3::Hasher::new();
    while let Some(chunk) = stream.next_chunk().await {
        if state.intent().is_cancelled() {
            return Err(StepError::Ended(EditError::Cancelled));
        }
        let chunk = chunk.map_err(remote_error)?;
        hasher.update(&chunk);
        file.write_all(&chunk).await.map_err(local_error)?;
    }
    file.flush().await.map_err(local_error)?;
    file.sync_all().await.map_err(local_error)?;
    Ok(*hasher.finalize().as_bytes())
}

/// The browser build has no local disk to pull a working copy onto (and archive
/// edits refuse before they get here on a host without one).
#[cfg(target_family = "wasm")]
async fn pull_archive(
    _parent: &dyn Volume,
    _remote_path: &AppPath,
    local_working: &Path,
    _state: &WriteOperationState,
) -> Result<[u8; 32], StepError> {
    Err(StepError::Ended(io_op(
        &crate::wire_paths::engine_text(&local_working),
        "no local disk",
    )))
}

/// Reaps stale upload temps left on the remote by a crash between a prior upload
/// and its swap (a `<archive>.cmdr-tmp-*` sibling holding the fully-uploaded new
/// bytes under a temp name — harmless, but untidy). Runs at the start of the next
/// edit of the SAME remote archive, the mirror of the local mutator's
/// `reap_sibling_temps`, but with three remote-specific guards:
///
/// - **One round-trip.** A single `list_directory` of the archive's parent, then a
///   `delete` per stale match. Nothing on the read path, no polling.
/// - **Age-gated.** Only leftovers older than [`REMOTE_TEMP_REAP_MIN_AGE`] are
///   removed, so a live upload from another Cmdr instance (same temp-name shape, a
///   fresh mtime) is never deleted mid-flight. An entry with no reported mtime is
///   treated as fresh and spared.
/// - **❌ Never a temp the in-flight ledger records** for this volume: a
///   recorded temp is a live upload of ours, or a swap a crash or an outage cut
///   off after the original's delete, whose temp is the archive's ONLY copy
///   until the volume's sweep lands it.
///
/// Matches ONLY this archive's own temp shape (`<archive-name>.cmdr-tmp-…`, files
/// only), so a sibling archive's temps and unrelated files are untouched.
///
/// Best-effort throughout: a listing or delete failure is logged at debug and
/// never fails or delays the user's edit.
async fn reap_remote_temps(
    state: &WriteOperationState,
    parent: &dyn Volume,
    parent_volume_id: &VolumeId,
    archive_path: &AppPath,
) {
    // Split by the app path: on Windows `Path` read a POSIX server's `a\b.zip` as `b.zip`
    // in `a`, so the reap listed that other folder and swept another archive's temps.
    let (Some(dir_app), Some(file_name)) = (archive_path.parent(), label_of(archive_path)) else {
        return;
    };
    // The mint's own prefix, so a temp shortened to fit is matched too.
    let prefix = temp_sibling_prefix(&file_name);

    let entries = match parent.list_directory(dir_app, None).await {
        Ok(entries) => entries,
        Err(err) => {
            log::debug!(target: "archive_remote_edit", "skipping remote temp reap ({}): {err}", LogPrivate::dir_path(dir_app), err = LogError(&err));
            return;
        }
    };

    let now_secs = crate::rt::wall_now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    let min_age_secs = REMOTE_TEMP_REAP_MIN_AGE.as_secs();

    for entry in entries {
        if entry.is_directory || !entry.name.wire().starts_with(&prefix) {
            continue;
        }
        // ❗ A listed name is the server's word: one that isn't one plain name
        // (`<temp>/../../x`) joins onto a path outside `dir`, so it's never reaped.
        // It joins as a listed name (the typed join): `Path::join` put a `\` between
        // the remote folder and the name on Windows, so a real temp was never reaped.
        let temp_app = match AppName::from_app_spelling(&entry.name.wire()) {
            Ok(_) => ListedName::new(&entry.name.wire())
                .ok()
                .and_then(|name| name.under(dir_app).ok()),
            Err(_) => None,
        };
        let Some(temp_app) = temp_app else {
            log::debug!(target: "archive_remote_edit", "leaving a listed temp that isn't one plain name: {}", LogPrivate::name(&entry.name));
            continue;
        };
        // Spare anything without a confirmably-old mtime: an unknown mtime, or one
        // younger than the threshold (a possible live upload), is left alone.
        let old_enough = entry
            .modified_at
            .is_some_and(|modified| now_secs.saturating_sub(modified) >= min_age_secs);
        if !old_enough || in_flight_temps::is_recorded_on(state, parent_volume_id, parent.root(), &temp_app) {
            continue;
        }
        if let Err(err) = parent.delete(&temp_app).await {
            log::debug!(target: "archive_remote_edit", "couldn't reap remote temp {}: {err}", LogPrivate::file_path(&temp_app), err = LogError(&err));
        }
    }
}

#[cfg(test)]
#[path = "remote_changed_meanwhile_tests.rs"]
mod remote_changed_meanwhile_tests;
#[cfg(test)]
#[path = "remote_outage_tests.rs"]
mod remote_outage_tests;
#[cfg(test)]
#[path = "remote_reap_tests.rs"]
mod remote_reap_tests;
#[cfg(test)]
#[path = "remote_test_support.rs"]
mod remote_test_support;
#[cfg(test)]
#[path = "remote_tests.rs"]
mod remote_tests;
#[cfg(test)]
#[path = "remote_unsure_tests.rs"]
mod remote_unsure_tests;
