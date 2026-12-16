//! Tauri commands for write operations (create, copy, move, delete, trash) and scan preview.

use crate::commands::settled::broadcast_settled;
use crate::operations_host::{
    TauriEventSink, TauriScanPreviewSink, operations, refuse_instant_not_installed, refuse_not_installed,
    refuse_scan_preview_not_installed, wire,
};
use cmdr_operations::{
    ConflictId, ConflictResolution, ConflictResolutionOutcome, LockedSourcesAnswer, LockedSourcesAnswerOutcome,
    MUTATION_REPLY_DEADLINE, MutationError, MutationReply, MutationSettled, OperationEventSink, ReadOnlySide,
    ScanPreviewPurpose, ScanPreviewRefusal, ScanPreviewStartResult, SourcesGoneAnswerOutcome, TrashRoutingAnswer,
    WriteOperationConfig, WriteOperationError, WriteOperationStartResult, reply_within, trash_routing_for_selection,
};
use std::path::PathBuf;
use std::sync::Arc;
use tokio::time::Duration;

use crate::file_system::Volume;
use crate::file_system::volume::manager::get_volume_manager;
use cmdr_fs::app_path::AppPathBuf;
use cmdr_fs::deadline::{DeadlineError, blocking_with_timeout, timeout_detached_typed};
use cmdr_operation_log::types::{Initiator, OperationId};

use super::expand_tilde;
use crate::commands::wire_path;
use crate::file_system::volume::manager::app_path_routes_over_its_parent;

/// Picks the source volume for a scan preview.
///
/// Routes a source a ROUTE serves — inside a `.zip`, or inside a repo's virtual
/// `.git` trees — to that read-only volume, so the preview scan reads the entries
/// the copy will actually read. Without it, such a source (whose display volume id
/// is the local parent drive, `"root"`) takes the local `std::fs` scan path,
/// finds 0 files because those paths have no inode, caches a 0-file preview, and
/// the copy reuses it: the extract-out "cancelled after 0 files" stall, and the
/// copy-out-of-a-snapshot dialog stuck forever on "Verifying before copy".
/// `app_path_routes_over_its_parent` is pure string work, so ordinary local/remote
/// scans pay nothing.
///
/// `None` means "scan the local filesystem directly" (the `std::fs` fast path);
/// `Some` means scan through the `Volume` trait. A non-local id no volume answers
/// for is refused: ❌ never fall back to `std::fs` for it, which walks an
/// `adb://…` path on the Mac and fails behind a Retry that can't help.
async fn scan_preview_source_volume(
    volume_id: &str,
    first_source: Option<&AppPathBuf>,
) -> Result<Option<Arc<dyn Volume>>, ScanPreviewRefusal> {
    // The `.zip` file itself is scanned as a plain file (one entry), never its contents, which is why the gate
    // asks about a path INSIDE a route.
    let routed_path = first_source.filter(|f| app_path_routes_over_its_parent(f)).cloned();
    let routed_source = if let Some(owned_source) = routed_path {
        // Bounded, because confirming a REMOTE archive boundary is real network
        // I/O and this runs BEFORE the preview exists — so the scan watchdog,
        // which bounds everything after, cannot cover it, and a wedged share
        // would hold the dialog on its spinner with no preview to give up on.
        // A deadline here degrades to the parent volume below, which reaches a
        // terminal outcome the ordinary way.
        let owned_id = volume_id.to_string();
        let resolved = timeout_detached_typed(
            Duration::from_secs(15),
            || DeadlineError::TimedOut,
            |detail| DeadlineError::Unexpected { detail },
            async move { Ok::<_, DeadlineError>(get_volume_manager().resolve(&owned_id, &owned_source).await) },
        )
        .await;
        // The route gates whether we actually got the routed volume: a mislabeled
        // `.zip`, a `.git` that isn't a repository, or a switched-off portal all
        // fall through to the parent, which the branches below handle.
        resolved.ok().and_then(|r| r.is_routed().then_some(r.volume).flatten())
    } else {
        None
    };
    if routed_source.is_some() {
        Ok(routed_source)
    } else if volume_id == "root" {
        Ok(None)
    } else {
        get_volume_manager()
            .get(volume_id)
            .map(Some)
            .ok_or_else(|| ScanPreviewRefusal::SourceNotConnected {
                volume_id: volume_id.to_string(),
            })
    }
}

/// Rejects a local write op that touches a path a ROUTE serves (an archive, a
/// repo's virtual `.git` trees, a restic repo's `Browse snapshots`), with the
/// typed read-only refusal: there's no file for `std::fs` to act on. Every question
/// confirms (❌ never the permissive `path_routes_over_its_parent`): a stat and magic
/// sniff, the portal switch, a read of the repo folder. So a real `foo.zip/`,
/// `.git/branches/`, or non-repo `Browse snapshots` takes writes.
///
/// `side` says which half of the transfer these paths are: a move OFF a snapshot is
/// refused by its SOURCE, and telling that user to choose a different destination names
/// the half that was fine. Callers that check both halves ask twice, once per side. A
/// backend safety net behind the frontend's read-only capability gating: the transfers
/// that legitimately cross a route (extract-out, copy out of a snapshot, writing into a
/// zip) run through `copy_between_volumes`, ❌ never this fast path. Boot disk only: ❗ a
/// path with NO native spelling (a scheme path, a POSIX `/x` on Windows, a name Win32
/// can't store) is REFUSED, fail closed, as no route question can be asked of it.
fn reject_if_routed_over_a_parent<'a>(
    paths: impl IntoIterator<Item = &'a AppPathBuf>,
    side: ReadOnlySide,
) -> Result<(), WriteOperationError> {
    for app in paths {
        let text = || app.wire().into_owned();
        let path = app.to_native().map_err(|why| WriteOperationError::IoError {
            message: cmdr_fs::error_detail::ErrorDetail::path_then(text(), format!(": {why}, no local file")),
            path: text(),
        })?;
        // Only a path INSIDE an archive is read-only; the `.zip` file itself is a regular file.
        if cmdr_archive::path_is_inside_archive(&path)
            || crate::file_system::git::wiring::portal_serves(app)
            || crate::file_system::restic::wiring::local_path_is_in_a_restic_view(app)
        {
            return Err(WriteOperationError::ReadOnlyDevice {
                path: text(), // The text the pane sent, as it always named the refusal.
                device_name: None,
                side,
            });
        }
    }
    Ok(())
}

/// Creates a folder. Thin pass-through to the managed create op
/// (`Operations::create_directory_managed`): expand tilde (root only), answer within
/// `MUTATION_REPLY_DEADLINE`, and ship the typed `MutationError` the frontend
/// renders its words from. A create still running at the deadline answers
/// `StillRunning` and reports its end on `mutation-settled`
/// (`crates/cmdr-operations/src/mutation_reply.rs`).
#[tauri::command]
#[specta::specta]
pub async fn create_directory(
    app: tauri::AppHandle,
    volume_id: Option<String>,
    parent_path: String,
    name: String,
    initiator: Initiator,
) -> Result<MutationReply, MutationError> {
    create_directory_replying(
        volume_id,
        parent_path,
        name,
        initiator,
        broadcast_settled(app, wire::MutationSettled),
    )
    .await
}

/// [`create_directory`] with the settle delivery passed in.
async fn create_directory_replying(
    volume_id: Option<String>,
    parent_path: String,
    name: String,
    initiator: Initiator,
    on_settled: impl FnOnce(MutationSettled) + Send + 'static,
) -> Result<MutationReply, MutationError> {
    create_entry_replying(NewEntry::Folder, volume_id, parent_path, name, initiator, on_settled).await
}

/// Creates an empty file. Same shape as [`create_directory`].
#[tauri::command]
#[specta::specta]
pub async fn create_file(
    app: tauri::AppHandle,
    volume_id: Option<String>,
    parent_path: String,
    name: String,
    initiator: Initiator,
) -> Result<MutationReply, MutationError> {
    create_file_replying(
        volume_id,
        parent_path,
        name,
        initiator,
        broadcast_settled(app, wire::MutationSettled),
    )
    .await
}

/// [`create_file`] with the settle delivery passed in.
async fn create_file_replying(
    volume_id: Option<String>,
    parent_path: String,
    name: String,
    initiator: Initiator,
    on_settled: impl FnOnce(MutationSettled) + Send + 'static,
) -> Result<MutationReply, MutationError> {
    create_entry_replying(NewEntry::File, volume_id, parent_path, name, initiator, on_settled).await
}

/// Which create a new-entry command runs.
#[derive(Clone, Copy)]
enum NewEntry {
    Folder,
    File,
}

/// The one body behind [`create_directory_replying`] and [`create_file_replying`].
async fn create_entry_replying(
    kind: NewEntry,
    volume_id: Option<String>,
    parent_path: String,
    name: String,
    initiator: Initiator,
    on_settled: impl FnOnce(MutationSettled) + Send + 'static,
) -> Result<MutationReply, MutationError> {
    let engine = operations().map_err(refuse_instant_not_installed)?;
    let parent = wire_path::start_path(&expand_parent(volume_id.as_deref(), &parent_path))?;
    // Named up front, so a `StillRunning` reply can say which operation to watch and cancel.
    let operation_id = cmdr_operation_log::new_operation_id();
    let reply_id = Some(operation_id.as_str().to_owned());
    match kind {
        NewEntry::Folder => {
            let work = engine.create_directory_managed_as(operation_id, volume_id, parent, name, initiator);
            reply_within(MUTATION_REPLY_DEADLINE, reply_id, work, on_settled).await
        }
        NewEntry::File => {
            let work = engine.create_file_managed_as(operation_id, volume_id, parent, name, initiator);
            reply_within(MUTATION_REPLY_DEADLINE, reply_id, work, on_settled).await
        }
    }
}

/// Expands tilde for local (`root`) parents only; volume paths are
/// volume-relative and must never be tilde-expanded.
fn expand_parent(volume_id: Option<&str>, parent_path: &str) -> String {
    if volume_id.unwrap_or("root") == "root" {
        expand_tilde(parent_path)
    } else {
        parent_path.to_string()
    }
}

// ============================================================================
// Write operations (copy, move, delete)
// ============================================================================

/// Turns a same-`root` move request into backend arguments: tilde-expanded
/// paths read at the edge (`wire_path`: a `..` source refuses the move), the
/// destination anchored on the boot volume, and the default config. A transfer
/// that touches a routed namespace on either end doesn't belong on the local
/// fast path (a copy out of a zip or a snapshot routes through
/// `copy_between_volumes`; writing INTO either is read-only), so it is refused
/// here.
fn local_transfer_request(
    sources: &[String],
    destination: &str,
    config: Option<WriteOperationConfig>,
) -> Result<(Vec<AppPathBuf>, AppPathBuf, WriteOperationConfig), WriteOperationError> {
    let sources = tilde_expanded_checked(sources)?;
    let destination = same_root_destination(destination)?;
    // Twice, so the refusal names the half that actually refused rather than
    // whichever path the loop happened to reach first.
    reject_if_routed_over_a_parent(sources.iter(), ReadOnlySide::Source)?;
    reject_if_routed_over_a_parent(std::iter::once(&destination), ReadOnlySide::Destination)?;
    Ok((sources, destination, config.unwrap_or_default()))
}

/// Sources a local start takes: each tilde expanded, then read at the command edge.
fn tilde_expanded_checked(sources: &[String]) -> Result<Vec<AppPathBuf>, WriteOperationError> {
    let expanded: Vec<String> = sources.iter().map(|s| expand_tilde(s)).collect();
    Ok(wire_path::start_paths(expanded.iter().map(String::as_str))?)
}

/// A same-`root` move's destination, the Move dialog's VOLUME-RELATIVE box text, as the app
/// path the start takes, anchored on the boot volume's root (`wire_path::start_destination`):
/// on Windows that root is `C:/`, so `/Users/x` is `C:/Users/x`; on macOS and Linux it's `/`,
/// and the path is the one sent. With no boot volume registered (a test), the text as sent,
/// tilde expanded. A `..` in it was resolved before this (`wire_path::transfer_destination`).
pub(super) fn same_root_destination(text: &str) -> Result<AppPathBuf, WriteOperationError> {
    same_root_destination_on(get_volume_manager().get(cmdr_fs::volume::DEFAULT_VOLUME_ID), text)
}

/// [`same_root_destination`] on a given boot volume (`~` expanded on a local root, as a
/// copy's destination is).
fn same_root_destination_on(root: Option<Arc<dyn Volume>>, text: &str) -> Result<AppPathBuf, WriteOperationError> {
    let Some(root) = root else {
        return Ok(wire_path::start_path(&expand_tilde(text))?);
    };
    let expanded = if root.local_path().is_some() {
        expand_tilde(text)
    } else {
        text.to_owned()
    };
    Ok(wire_path::start_destination(root.root(), &expanded)?)
}

/// Uses rename() for same-filesystem (instant), copy+delete for cross-filesystem.
/// Emits write-progress, write-complete, write-error, write-cancelled.
#[tauri::command]
#[specta::specta]
pub async fn move_files(
    app: tauri::AppHandle,
    sources: Vec<String>,
    destination: String,
    config: Option<WriteOperationConfig>,
    initiator: Initiator,
) -> Result<WriteOperationStartResult, WriteOperationError> {
    let events: Arc<dyn OperationEventSink> = Arc::new(TauriEventSink::new(app));
    move_files_with(events, sources, destination, config, initiator).await
}

/// [`move_files`] with the sink passed in.
async fn move_files_with(
    events: Arc<dyn OperationEventSink>,
    sources: Vec<String>,
    destination: String,
    config: Option<WriteOperationConfig>,
    initiator: Initiator,
) -> Result<WriteOperationStartResult, WriteOperationError> {
    // From the frontend's "Starting move operation" line to this one is the IPC hop (#1952).
    let (received, count) = (std::time::Instant::now(), sources.len());
    log::debug!("move command: received, paths: {count}");
    // Before `install` there is no engine to start on: refuse, never write.
    let engine = operations().map_err(refuse_not_installed)?;
    // The Move dialog's box: a typed `..` resolves where its probes resolve it.
    let destination = wire_path::transfer_destination(cmdr_fs::volume::DEFAULT_VOLUME_ID, destination).await?;
    let (sources, destination, config) = local_transfer_request(&sources, &destination, config)?;
    log::debug!("move command: paths read in {:.1?}", received.elapsed());
    // Same-`root` local move (the FE uses `move_between_volumes` whenever the
    // source and destination volumes differ), so no ejectable volume here.
    let started = engine
        .move_files_start(
            events,
            sources.clone(),
            destination,
            config,
            vec![],
            None,
            initiator,
            // No source binding: the user picked these in the pane they are looking at.
            None,
            // No typed sides: this is the same-`root` path, where both ends are the
            // boot volume and no drive can leave under it.
            None,
        )
        .await;
    log::debug!("move command: started {:.1?} after receipt", received.elapsed());
    crate::clipboard::cut_paste::claimed_by_start(started, &sources)
}

/// Recursively deletes files and directories. Same events as `move_files`.
/// When `volume_id` is provided and is not "root", routes through the Volume trait.
#[tauri::command]
#[specta::specta]
pub async fn delete_files(
    app: tauri::AppHandle,
    sources: Vec<String>,
    volume_id: Option<String>,
    config: Option<WriteOperationConfig>,
    initiator: Initiator,
) -> Result<WriteOperationStartResult, WriteOperationError> {
    let events: Arc<dyn OperationEventSink> = Arc::new(TauriEventSink::new(app));
    delete_files_with(events, sources, volume_id, config, initiator).await
}

/// [`delete_files`] with the sink passed in.
async fn delete_files_with(
    events: Arc<dyn OperationEventSink>,
    sources: Vec<String>,
    volume_id: Option<String>,
    config: Option<WriteOperationConfig>,
    initiator: Initiator,
) -> Result<WriteOperationStartResult, WriteOperationError> {
    // Before `install` there is no engine to start on: refuse, never write.
    let engine = operations().map_err(refuse_not_installed)?;
    let is_local = volume_id.as_deref().unwrap_or("root") == "root";
    // Read at the command edge (`wire_path`): `x/link/` names the link, and a `..`
    // refuses the whole delete before anything goes.
    let sources = if is_local {
        tilde_expanded_checked(&sources)?
    } else {
        wire_path::start_paths(sources.iter().map(String::as_str))?
    };
    let config = config.unwrap_or_default();

    // Deleting an entry INSIDE an archive routes to the managed archive-edit
    // driver inside `delete_files_start` (a `{ delete }` changeset), so no
    // rejection here. The `.zip` file itself deletes on the normal path.
    engine
        .delete_files_start(events, sources, config, volume_id, initiator, None)
        .await
}

/// Moves files to macOS Trash. Same events as `move_files` but with `operationType: trash`.
#[tauri::command]
#[specta::specta]
pub async fn trash_files(
    app: tauri::AppHandle,
    sources: Vec<String>,
    item_sizes: Option<Vec<u64>>,
    config: Option<WriteOperationConfig>,
    initiator: Initiator,
) -> Result<WriteOperationStartResult, WriteOperationError> {
    // Before `install` there is no engine to start on: refuse, never write.
    let engine = operations().map_err(refuse_not_installed)?;
    let sources = tilde_expanded_checked(&sources)?;
    let config = config.unwrap_or_default();

    // Trashing an entry inside a routed namespace is a mutation of the thing that
    // holds it, so the refusing half is the source the user selected.
    reject_if_routed_over_a_parent(sources.iter(), ReadOnlySide::Source)?;

    let events: Arc<dyn OperationEventSink> = Arc::new(TauriEventSink::new(app));
    engine
        .trash_files_start(
            events, sources, item_sizes, config, initiator,
            // No source binding: the user picked these in the pane they are looking at.
            None,
        )
        .await
}

/// Paths come from the pane the user is looking at, so this is a read-tier
/// question. The work is a `canonicalize` plus an `lstat` per selected item; the
/// timeout only bites when one of them sits on a hung mount.
const TRASH_ROUTING_TIMEOUT: Duration = Duration::from_secs(2);

/// Answers whether an F8 over `sources` has to run as a permanent delete because
/// the selection holds online-only content in a cloud-storage folder, which a
/// trash would download before it could move.
///
/// Asked before the confirmation dialog opens, so the dialog can say why it's
/// asking about a delete. A timeout degrades to `Trash`, which is today's
/// behavior: the attempt goes to the OS and a refusal speaks for itself. The
/// answer's `folder_may_hold_online_only` says the dialog's own scan walk still
/// has to finish the question; see `delete/cloud_trash.rs`.
#[tauri::command]
#[specta::specta]
pub async fn trash_routing_for_paths(sources: Vec<String>) -> TrashRoutingAnswer {
    let sources: Vec<PathBuf> = sources.iter().map(|s| PathBuf::from(expand_tilde(s))).collect();
    blocking_with_timeout(TRASH_ROUTING_TIMEOUT, TrashRoutingAnswer::TRASH, move || {
        trash_routing_for_selection(&sources)
    })
    .await
}

#[tauri::command]
#[specta::specta]
pub fn cancel_write_operation(operation_id: String, rollback: bool) {
    // Before `install` nothing is registered to cancel.
    if let Ok(engine) = operations() {
        engine.cancel_write_operation(&OperationId::from_wire(operation_id), rollback);
    }
}

// ============================================================================
// Scan preview (for Copy dialog live stats)
// ============================================================================

/// Scans source files for Copy dialog stats. Results are cached for reuse by the actual copy.
/// Emits scan-preview-progress, scan-preview-complete, scan-preview-error, scan-preview-cancelled.
///
/// When `source_volume_id` is provided and is not "root", the scan uses the Volume trait
/// (enabling MTP and other non-local volumes). Otherwise, uses `std::fs` for local scanning.
#[tauri::command]
#[specta::specta]
pub async fn start_scan_preview(
    app: tauri::AppHandle,
    // The dialog's own, so its Cancel frees the preview before this answers.
    preview_id: String,
    sources: Vec<String>,
    source_volume_id: Option<String>,
    progress_interval_ms: Option<u64>,
    // Which dialog this walk serves: a transfer's also builds its live tree,
    // a compress's samples a compressed-size estimate (local sources only).
    purpose: ScanPreviewPurpose,
    // What the transfer will leave out, so the totals match what it writes
    // (`cmdr_fs::os_junk_files`). `None` (a delete) is `Include`.
    os_junk_files: Option<cmdr_fs::os_junk_files::OsJunkFiles>,
) -> Result<ScanPreviewStartResult, ScanPreviewRefusal> {
    let (received, count) = (std::time::Instant::now(), sources.len()); // after the IPC hop (#1952)
    let volume_id = source_volume_id.unwrap_or_else(|| "root".to_string());
    let is_local = volume_id == "root";
    let sources: Vec<AppPathBuf> = sources // a `..` row (a logged sender bug) has nothing to preview
        .iter()
        .filter_map(|row| wire_path::pre_check_path(row, is_local).ok())
        .collect();

    let source_volume = scan_preview_source_volume(&volume_id, sources.first()).await?;

    let progress_interval = progress_interval_ms.unwrap_or(500);
    let events = Arc::new(TauriScanPreviewSink::new(app));
    let Ok(engine) = operations() else {
        return Ok(refuse_scan_preview_not_installed(&*events, preview_id));
    };
    let started = engine.start_scan_preview(
        events,
        preview_id,
        sources,
        source_volume,
        volume_id,
        progress_interval,
        purpose,
        os_junk_files.unwrap_or_default(),
    );
    let took = received.elapsed();
    log::debug!("scan preview command: started {took:.1?} after receipt, paths: {count}");
    started
}

#[tauri::command]
#[specta::specta]
pub fn cancel_scan_preview(preview_id: String) {
    // Before `install` there's no walk to cancel.
    if let Ok(engine) = operations() {
        engine.cancel_scan_preview(&preview_id);
    }
}

/// In Stop mode, the operation pauses on conflict and waits for this call to
/// proceed. The `write-conflict` event reaches every webview, so several
/// surfaces can be showing the same prompt; the returned outcome tells this
/// caller whether ITS answer is the one the operation acted on, so a surface
/// that lost the race takes its prompt down instead of hanging on it.
///
/// `conflict_id` names the clash being answered (it arrives on the event). An
/// answer for a clash the operation has already moved past is refused as
/// `stale_answer` rather than applied to whatever it is parked on now.
#[tauri::command]
#[specta::specta]
pub fn resolve_write_conflict(
    operation_id: String,
    conflict_id: ConflictId,
    resolution: ConflictResolution,
    apply_to_all: bool,
) -> ConflictResolutionOutcome {
    operations().map_or(ConflictResolutionOutcome::UnknownOperation, |engine| {
        engine.resolve_write_conflict(
            &OperationId::from_wire(operation_id),
            conflict_id,
            resolution,
            apply_to_all,
        )
    })
}

/// Carries a queued operation on without the sources that left while it waited
/// (the person's "Move the rest"). It asked through `write-sources-gone`;
/// cancelling instead is the ordinary `cancel_operation`. The outcome says
/// whether this answer is the one that reached it.
#[tauri::command]
#[specta::specta]
pub fn continue_without_gone_sources(operation_id: String) -> SourcesGoneAnswerOutcome {
    operations().map_or(SourcesGoneAnswerOutcome::UnknownOperation, |engine| {
        engine.continue_without_gone_sources(&OperationId::from_wire(operation_id))
    })
}

/// Answers a move that asked, through `write-locked-sources`, whether to unlock
/// its Locked items: Move anyway or Skip them. Cancelling instead is the ordinary
/// `cancel_operation`. The outcome says whether this answer is the one that
/// reached it.
#[tauri::command]
#[specta::specta]
pub fn answer_locked_sources(operation_id: String, answer: LockedSourcesAnswer) -> LockedSourcesAnswerOutcome {
    operations().map_or(LockedSourcesAnswerOutcome::UnknownOperation, |engine| {
        engine.answer_locked_sources(&OperationId::from_wire(operation_id), answer)
    })
}

#[cfg(test)]
#[path = "write_ops_restic_test.rs"]
mod write_ops_restic_test;

#[cfg(test)]
#[path = "write_ops_wire_path_test.rs"]
mod write_ops_wire_path_test;

#[cfg(test)]
#[path = "write_ops_destination_test.rs"]
mod write_ops_destination_test;

#[cfg(test)]
#[path = "write_ops_test.rs"]
mod tests;
