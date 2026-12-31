//! The question one clash between volumes puts to a person: what the prompt shows, the wait for
//! the answer, and what the answer comes to. When to ask, and what the answer then does, is
//! `conflict.rs`'s.

use std::sync::Arc;

use super::super::super::conflict::{
    ApplyToAll, ClashKind, answered_resolution_for_clash, apply_to_all_effective, record_answer,
};
use super::super::super::conflict_compare::{self, ClashCompare};
use super::super::super::conflict_look::{AskedAbout, needs_another_look};
use super::super::super::event_sinks::OperationEventSink;
use super::super::super::look_alike::is_look_alike_clash_at;
use super::super::super::state::WriteOperationState;
use super::super::super::types::{ConflictResolution, KnownSize, WriteConflictEvent, WriteConflictResolvedEvent};
use super::super::volume_outage::through_outages;
use super::conflict_conditional::reduce_volume_conditional_resolution;
use super::transfer_error::{AtPath, PathRole, PathedVolumeError, failed_path_text};
use cmdr_fs::app_path::AppPath;
use cmdr_fs::ignore_poison::IgnorePoison;
use cmdr_fs::log_private::LogPrivate;
use cmdr_fs::volume::{EntryKind, Volume, VolumeError};
use cmdr_operation_log::types::OperationId;

/// The clash a prompt is about, as `conflict.rs::decide_volume_conflict` read it.
pub(super) struct PromptedClash<'a> {
    pub(super) source: (&'a Arc<dyn Volume>, &'a AppPath),
    pub(super) dest: (&'a Arc<dyn Volume>, &'a AppPath),
    pub(super) kind: ClashKind,
    pub(super) source_is_directory: bool,
    pub(super) destination_is_directory: bool,
    pub(super) source_size_hint: Option<u64>,
    /// Whether a person was asked about this clash already, and the destination changed meanwhile.
    pub(super) changed_while_asked: bool,
}

/// What asking came to.
pub(super) enum Asked {
    /// Carry this out: the answer, conditionals already reduced, onto what the last look found.
    Answered(ConflictResolution, DestinationNow),
    /// The destination changed, or an "...all" answer came while this task queued: decide the clash
    /// from what's there now. `was_asked`: a person had been asked about this very clash. An "all"
    /// answer is latched by then and settles the next round; one for this item alone asks again.
    Again { was_asked: bool },
}

/// What the resolver knows to be at the destination as it applies an answer.
#[derive(Debug, Clone, Copy)]
pub(super) enum DestinationNow {
    /// The item the answer is about.
    Holds { is_directory: bool },
    /// Nothing: it went while the person was asked. ❗ Whatever comes to the name from here on is
    /// nobody's to replace.
    Gone,
}

/// Whether `path` on `dest_volume` is a directory, for the branches that decide
/// what to clear out of the way.
///
/// "It isn't there" is an answer, and the honest one: a destination that raced
/// away between conflict detection and resolution has nothing to protect, and
/// failing the item there would break a write that would simply have succeeded.
/// Every other error is a refusal to answer, and ❌ must not become `false`:
/// both callers route a `false` into an arm that clears the name.
///
/// A LINK is not a directory here, whatever it points at: a merge into one
/// would land the source's files in the link's target, outside the folder the
/// user picked. It meets a folder as the type clash it is.
///
/// A stat is safe to ask twice, so a destination that drops as it's asked is
/// waited for (`through_outages`) and asked again, ❌ never answered by guess.
///
/// Pathed inside the wait, so a share that stays gone keeps what the wait
/// learned (`ServerConnectionLost`), ❌ never a bare `VolumeError`, which has
/// nowhere to keep it.
pub(super) async fn resolve_dest_is_directory(
    state: &Arc<WriteOperationState>,
    dest_volume: &Arc<dyn Volume>,
    path: &AppPath,
) -> Result<bool, PathedVolumeError> {
    let asked = through_outages(state, &[dest_volume], || async move {
        dest_volume.entry_kind(path).await.at_destination(path)
    })
    .await;
    match asked {
        Ok(kind) => Ok(kind == EntryKind::Directory),
        Err(e) if matches!(e.error, VolumeError::NotFound(_)) => Ok(false),
        Err(e) => Err(e),
    }
}

/// What stands at `path` now, riding out a dropped share.
async fn look_at(
    state: &Arc<WriteOperationState>,
    volume: &Arc<dyn Volume>,
    path: &AppPath,
) -> Result<AskedAbout, PathedVolumeError> {
    through_outages(state, &[volume], || async move {
        let looked = AskedAbout::on_volume(state.scope().host(), &**volume, path).await;
        looked.at_destination(path)
    })
    .await
}

/// Asks what to do with `clash`, and looks once more when the answer is in: one that may replace
/// something holds only for the item it was about.
///
/// ❗ The caller holds `state.conflict_dispatch_lock` across this call AND across carrying the
/// answer out.
pub(super) async fn ask_a_person(
    clash: PromptedClash<'_>,
    events: &dyn OperationEventSink,
    operation_id: &OperationId,
    state: &Arc<WriteOperationState>,
    apply_to_all: &std::sync::Mutex<ApplyToAll>,
) -> Result<Asked, PathedVolumeError> {
    let PromptedClash {
        source: (source_volume, source_app),
        dest: (dest_volume, dest_app),
        kind,
        source_is_directory,
        destination_is_directory,
        source_size_hint,
        changed_while_asked,
    } = clash;

    // Cancel check, load-bearing: on cancel, dropping the oneshot sender
    // unblocks only the ONE task currently awaiting `rx`. A task parked on
    // the dispatch mutex would otherwise acquire it next and emit a fresh
    // `write-conflict` that no one will ever answer (the dialog is tearing
    // down) — a hang. Bail with `Cancelled` before emitting anything.
    if state.work_stopped() {
        return Err(cancelled_at(dest_app));
    }

    // Re-check the latch under the lock. While this task waited on the
    // mutex, the task ahead of it may have answered with an "…all" choice
    // that resolves this clash too. That wait was as long as a person takes, so what
    // was read before it is no ground to replace anything: the next round reads the
    // destination again and finds the latch, with no prompt.
    let latched_meanwhile = apply_to_all_effective(&apply_to_all.lock_ignore_poison(), kind);
    if let Some(saved) = latched_meanwhile {
        let saved = saved.at(kind, LogPrivate::path(dest_app));
        // ❗ A latched Stop would come straight back here: the resolver refuses it.
        return Ok(match saved {
            ConflictResolution::Stop => Asked::Answered(
                saved,
                DestinationNow::Holds {
                    is_directory: destination_is_directory,
                },
            ),
            _ => Asked::Again { was_asked: false },
        });
    }

    // Before the facts below, which describe the shape `kind` was read as.
    let asked_about = look_at(state, dest_volume, dest_app).await?;
    if resolve_dest_is_directory(state, dest_volume, dest_app).await? != destination_is_directory {
        return Ok(Asked::Again { was_asked: false });
    }

    // Need to prompt user - gather metadata for the conflict event.
    // Source size: the pre-flight scan hint is authoritative for both
    // file and folder sources. Surface it opportunistically — `None`
    // ("unknown") when no hint reached us (the same-volume move fast
    // path runs no pre-flight scan), which the FE renders as
    // `(unknown)`, mirroring the destination side.
    let source_size: Option<u64> = source_size_hint;

    // Pull mtimes via `get_metadata` so the per-file conflict dialog
    // can render its "(newer)" / "(older)" annotations on volume copies
    // (MTP, SMB) the same way it does on local-FS. Both sides may
    // legitimately return `None` (SMB servers vary on `modified_at`);
    // we surface that as `None` and the FE simply omits the annotation.
    //
    // Fired only on the Stop path (user-prompted), so the extra two
    // round-trips never run for Skip / Overwrite / Rename / conditional
    // policies. Each is bounded by the time the user takes to click,
    // so the cost is invisible.
    let source_modified: Option<i64> = source_volume
        .get_metadata(source_app)
        .await
        .ok()
        .and_then(|m| m.modified_at)
        .map(|s| s as i64);
    let destination_meta = dest_volume.fresh_metadata(dest_app).await.ok();
    let destination_modified: Option<i64> = destination_meta.as_ref().and_then(|m| m.modified_at).map(|s| s as i64);

    // Destination size: the stat just above, ❌ never the caller's hint, which can come
    // from a listing older than the look the answer is held to.
    // A folder destination has no meaningful size, so it stays `None`
    // and the FE renders "(unknown)", mirroring the source side.
    //
    // ❗ NEVER fabricate a `0` for a missing size: it tells the user "Existing:
    // 0 bytes" about a file with content. `None` is the honest unknown.
    let dest_size: Option<u64> = if destination_is_directory {
        None
    } else {
        destination_meta.as_ref().and_then(|m| m.size)
    };
    let destination_is_newer = matches!((source_modified, destination_modified), (Some(s), Some(d)) if d > s);
    // Collapse to `None` when either side is unknown.
    let size_difference = match (dest_size, source_size) {
        (Some(d), Some(s)) => Some(d as i64 - s as i64),
        _ => None,
    };

    let compare = if source_is_directory || destination_is_directory {
        ClashCompare::default()
    } else {
        ClashCompare::of_volumes(state, (source_volume, source_app), (dest_volume, dest_app)).await
    };

    // Arm the conflict slot BEFORE emitting the event. A responder (the
    // FE's `resolve_write_conflict`, or a test responder sink that
    // answers inside its `emit_conflict` callback) can only answer a
    // conflict it has observed; if the event reached it before the slot
    // was armed, its answer would land on nothing and the op's
    // `rx.await` below would hang. Arming first makes the sender
    // available the instant the event is in the responder's hands.
    //
    // Arming also mints this clash's id and builds the event around it,
    // so the question the slot holds and the one on the wire are the
    // same value: an answer has to name that id, and one meant for a
    // clash this operation has already left behind can't decide the
    // next one.
    let (tx, rx) = tokio::sync::oneshot::channel();
    let event = state
        .conflict_slot
        .arm_comparing(tx, compare.files, |conflict_id| WriteConflictEvent {
            operation_id: operation_id.to_string(),
            conflict_id,
            source_path: failed_path_text(source_app),
            destination_path: failed_path_text(dest_app),
            source_size: source_size.map(|bytes| KnownSize::Exact { bytes }),
            destination_size: dest_size.map(|bytes| KnownSize::Exact { bytes }),
            source_modified,
            destination_modified,
            destination_is_newer,
            size_difference,
            source_is_directory,
            destination_is_directory,
            destination_is_look_alike: is_look_alike_clash_at(source_app, dest_app),
            destination_changed: changed_while_asked,
            refused_name: None,
            compare_volumes: compare.volumes,
            comparing: false,
        });

    if state.withdraw_question_if_stopped() {
        return Err(cancelled_at(dest_app));
    }

    // Say that the operation has parked on a person, before the prompt
    // goes out and while the slot is armed. A concurrent copy usually
    // has other tasks still emitting, but a serial one (MTP, a
    // single-file copy) goes as quiet as a local one does, and the same
    // frozen speed sits on screen. Local twin: `../../conflict.rs`.
    state.announce_human_wait(events);

    let event_conflict_id = event.conflict_id;
    events.emit_conflict(event);
    conflict_compare::start(state, operation_id, event_conflict_id);

    // Wait for user to call resolve_write_conflict.
    match rx.await {
        Ok(response) => {
            // The wait is over, and this tick is what puts the speed back.
            state.announce_human_wait(events);
            // And this clash is over, for every surface showing it, not
            // only the one whose own call returned. Local twin:
            // `../../conflict.rs`.
            events.emit_conflict_resolved(WriteConflictResolvedEvent {
                operation_id: operation_id.to_string(),
                conflict_id: event_conflict_id,
            });
            // Save the original (unreduced) variant under the right bucket so
            // subsequent clashes re-evaluate the conditional variants against
            // their own metadata. Recording also flips the "first-clash"
            // flag whether or not the user picked an apply-to-all option, so
            // a later file→folder "* all" choice won't be considered "first"
            // if a regular clash happened earlier in this op, and reports a
            // latched policy to every window.
            record_answer(
                state,
                &mut apply_to_all.lock_ignore_poison(),
                kind,
                response.resolution,
                response.apply_to_all,
            );
            // Hold the answer to what it can consent to at this shape
            // before the conditional reduction, which across types
            // would be comparing against a directory. Local twin:
            // `../../conflict.rs`.
            let answered = answered_resolution_for_clash(response.resolution, kind, LogPrivate::path(dest_app));
            let effective = reduce_volume_conditional_resolution(
                state,
                answered,
                source_volume,
                source_app,
                dest_volume,
                dest_app,
                source_size,
            )
            .await?;
            let as_asked = DestinationNow::Holds {
                is_directory: destination_is_directory,
            };
            if !needs_another_look(response.resolution) {
                return Ok(Asked::Answered(effective, as_asked));
            }
            // ❗ The look comes LAST: each question before it can wait out a dropped share for minutes,
            // and nothing may change unseen meanwhile. A store without folder entries has a look at a
            // folder find nothing, so the type has a say in what's gone. A comparison that came to a Skip
            // replaces nothing, so the type can stay as asked.
            let is_directory = match effective {
                ConflictResolution::Overwrite => resolve_dest_is_directory(state, dest_volume, dest_app).await?,
                _ => destination_is_directory,
            };
            let now = look_at(state, dest_volume, dest_app).await?;
            if now.is_gone() && !(is_directory && asked_about.is_gone()) {
                // Nothing to compare or to consent to: the item takes the free name.
                return Ok(Asked::Answered(ConflictResolution::Overwrite, DestinationNow::Gone));
            }
            if is_directory != destination_is_directory || !asked_about.covers(&now) {
                return Ok(Asked::Again { was_asked: true });
            }
            Ok(Asked::Answered(effective, as_asked))
        }
        // Sender dropped = operation cancelled
        Err(_) => Err(cancelled_at(dest_app)),
    }
}

/// The cancel that ended a clash, as the walk and the drivers expect it:
/// `VolumeError::Cancelled`, which the post-loop reclassifies as a cancel.
fn cancelled_at(dest_path: &AppPath) -> PathedVolumeError {
    PathedVolumeError::new(
        PathRole::Destination,
        dest_path,
        VolumeError::Cancelled("Operation cancelled by user".into()),
    )
}
