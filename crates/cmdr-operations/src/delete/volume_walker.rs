//! The volume-aware delete (MTP, SMB, a `LocalVolume` folder, anything
//! behind a `Volume`): an oracle-aware recursive listing, then the files
//! (`volume_files.rs`), then the folders. The local-FS twin is `walker.rs`.

use cmdr_fs::app_path::{AppPath, AppPathBuf};
use cmdr_operation_log::types::OperationId;
use std::collections::HashMap;
use std::sync::Arc;

use super::super::event_sinks::OperationEventSink;
use super::super::state::WriteOperationState;
use super::super::target_binding::TargetExpectation;
use super::super::transfer::volume::failed_path_text;
use super::super::types::{
    DryRunResult, SourceItemOutcome, WriteOperationConfig, WriteOperationError, WriteOperationPhase,
    WriteOperationType, WriteProgressEvent, WriteSourceItemDoneEvent,
};
use super::completed::{emit_deleted, emit_stopped};
use super::folder_stayed::{folder_stayed, still_holds_items};
use super::outage::{EntryStop, Listed, Removed, Start};
use super::run::DeleteRun;
use super::volume_files::FileDeletes;
use super::volume_loops;
use super::volume_scan::{VolumeDeleteEntry, VolumeScanTracker, listed_in_parent_listing, scan_volume_recursive};
use cmdr_fs::volume::{EntryKind, Volume, VolumeId};

/// Counts each top-level source's entries down as the delete removes them, so
/// `source_item_done` fires once per source, after its LAST entry (a
/// folder's own, which goes after its files). The local walker's
/// `SourceItemTracker` does the same over its flat file list; this one keys on
/// the scan's entries, which include the folders.
///
/// ❗ Without it a volume delete reported no source at all, and a caller that
/// tracks outcomes per source (an approved AI suggestion's ops) read every one
/// as never reached.
pub(super) struct SourceCountdown {
    /// Each source still counting down, keyed by its text, with the source itself.
    remaining: HashMap<String, (AppPathBuf, usize)>,
    /// Sources a folder of which the delete left standing: one still holding
    /// something refuses, and stays.
    kept: std::collections::HashSet<String>,
}

impl SourceCountdown {
    fn new(sources: &[AppPathBuf], entries: &[VolumeDeleteEntry]) -> Self {
        let mut remaining = HashMap::new();
        for source in sources {
            remaining.insert(source.wire().into_owned(), (source.clone(), 0));
        }
        let mut counted = Self {
            remaining,
            kept: std::collections::HashSet::new(),
        };
        for entry in entries {
            if let Some(source) = counted.source_of(&entry.path)
                && let Some((_, count)) = counted.remaining.get_mut(&source)
            {
                *count += 1;
            }
        }
        counted
    }

    /// The top-level source `path` sits under (or is): the nearest ancestor
    /// that's a source. Bounded by the path's depth, never by the source count.
    ///
    /// ❗ By wire TEXT, cut at each `/`: the walk names every entry by its listing row,
    /// under its source's own spelling, so an ancestor is a prefix ending at a `/`.
    /// Hashing an `AppPath` (or asking its `parent`) parses its names, which made
    /// a 400-level tree's countdown quadratic and timed out
    /// (`volume_deep_tree_tests.rs`).
    fn source_of(&self, path: &AppPath) -> Option<String> {
        let wire = path.wire();
        std::iter::successors(Some(wire.as_ref()), |text| {
            text.rfind('/')
                .map(|cut| &text[..cut])
                .filter(|parent| !parent.is_empty())
        })
        .find(|ancestor| self.remaining.contains_key(*ancestor))
        .map(str::to_owned)
    }

    /// One entry of a source is done (`removed` false: a folder that stayed).
    /// Emits the source's event when that was its last entry.
    pub(super) fn entry_done(
        &mut self,
        events: &dyn OperationEventSink,
        operation_id: &OperationId,
        path: &AppPath,
        removed: bool,
    ) {
        let Some(source) = self.source_of(path) else {
            return;
        };
        if !removed {
            self.kept.insert(source.clone());
        }
        let Some((_, count)) = self.remaining.get_mut(&source) else {
            return;
        };
        *count = count.saturating_sub(1);
        if *count > 0 {
            return;
        }
        let Some((source_path, _)) = self.remaining.remove(&source) else {
            return;
        };
        let kept = self.kept.contains(&source);
        events.emit_source_item_done(WriteSourceItemDoneEvent {
            operation_id: operation_id.to_string(),
            source_path: failed_path_text(&source_path),
            // Every file the scan listed under it is unlinked, so only a folder can
            // have stayed, over something no path reaches or that arrived meanwhile.
            source_removed: !kept,
            outcome: if kept {
                SourceItemOutcome::Skipped
            } else {
                SourceItemOutcome::Done
            },
            skip_reason: None,
        });
    }
}

/// Emits `write-cancelled` when `result` is `Err(Cancelled)`. Use this after
/// every top-level `scan_volume_recursive` call so the FE sees the proper
/// terminal event before the error propagates up. See `scan_volume_recursive`'s
/// "Cancel contract" doc for why this is the caller's responsibility. The files the scan counted are
/// all still there, so the event says none went.
fn emit_cancelled_if_aborted(
    result: Result<(), WriteOperationError>,
    events: &dyn OperationEventSink,
    state: &WriteOperationState,
    operation_id: &OperationId,
) -> Result<(), WriteOperationError> {
    match result {
        Err(WriteOperationError::Cancelled { .. }) => Err(emit_stopped(
            events,
            state,
            operation_id,
            WriteOperationType::Delete,
            None,
        )),
        other => other,
    }
}

/// [`delete_volume_files_with_progress_probed`] with no pre-check answers: the
/// entry tests drive the walk through. The volume delete's own start comes
/// through `volume_start.rs`, which runs the already-gone pre-check first.
#[cfg(any(test, feature = "testing"))]
#[allow(
    clippy::too_many_arguments,
    reason = "Matches the parameter pattern of other write operation functions"
)]
pub(crate) async fn delete_volume_files_with_progress_inner(
    volume: Arc<dyn Volume>,
    volume_id: &VolumeId,
    events: &dyn OperationEventSink,
    operation_id: &OperationId,
    state: &Arc<WriteOperationState>,
    sources: &[AppPathBuf],
    config: &WriteOperationConfig,
) -> Result<(), WriteOperationError> {
    delete_volume_files_with_progress_probed(
        volume,
        volume_id,
        events,
        operation_id,
        state,
        sources,
        config,
        &HashMap::new(),
    )
    .await
}

/// [`delete_volume_files_with_progress_probed`] for the one file at `source`, which the caller
/// read as `live` a moment ago: a synchronize run's own re-check (`synchronize/run.rs`).
///
/// ❗ The walk then asks the volume nothing before the delete. On a phone its question lists the whole
/// folder, seconds in which somebody can save the file. A volume that holds links is still asked, since
/// `live` doesn't tell a link from a file.
#[allow(
    clippy::too_many_arguments,
    reason = "Matches the parameter pattern of other write operation functions"
)]
pub(crate) async fn delete_volume_file_read_as(
    volume: Arc<dyn Volume>,
    volume_id: &VolumeId,
    events: &dyn OperationEventSink,
    operation_id: &OperationId,
    state: &Arc<WriteOperationState>,
    source: &AppPathBuf,
    live: &TargetExpectation,
    config: &WriteOperationConfig,
) -> Result<(), WriteOperationError> {
    let mut probed = HashMap::new();
    if let TargetExpectation::File { size, .. } = live
        && !volume.backend_kind().has_symlinks()
    {
        let kind = EntryKind::File;
        probed.insert(source.clone(), Listed { kind, size: *size });
    }
    let sources = std::slice::from_ref(source);
    delete_volume_files_with_progress_probed(volume, volume_id, events, operation_id, state, sources, config, &probed)
        .await
}

/// Deletes files on a non-local volume (like MTP) with progress reporting.
///
/// Uses `volume.list_directory()` for scanning, and `volume.delete()` per file or
/// `volume.delete_files()` per batch where the backend batches
/// (`Volume::delete_batch_size`), then `volume.delete_directory()` per folder.
/// Emits the same events as `delete_files_with_progress` so the frontend progress
/// dialog works unchanged.
///
/// `probed` is what the already-gone pre-check's probe learned of each
/// top-level source (`already_gone::split_on`), or the caller's own check, so the walk asks the volume
/// nothing twice.
#[allow(
    clippy::too_many_arguments,
    reason = "the walk's inputs plus the pre-check's answers"
)]
pub(super) async fn delete_volume_files_with_progress_probed(
    volume: Arc<dyn Volume>,
    volume_id: &VolumeId,
    events: &dyn OperationEventSink,
    operation_id: &OperationId,
    state: &Arc<WriteOperationState>,
    sources: &[AppPathBuf],
    config: &WriteOperationConfig,
    probed: &HashMap<AppPathBuf, Listed>,
) -> Result<(), WriteOperationError> {
    use std::sync::atomic::Ordering;

    // Phase 1: Scan. Recursively enumerate the tree via volume.list_directory().
    let run = DeleteRun::before_the_walk(&volume, state, sources);
    // Fast path: if the scan preview already enumerated the top-level shape (file
    // vs dir + size per source), reuse it. The per-source `top_level_is_directory`
    // and `total_bytes` flags come from `CachedScanResult::per_path` populated by
    // `run_volume_scan_preview`. We still need to recurse into top-level dirs to
    // get the per-file paths delete needs — but the recursion's walker is now
    // oracle-aware, so a watched subtree skips the `list_directory` round-trip.
    let previews = state.scope().stores().previews();
    let cached_scan = config
        .preview_id
        .as_deref()
        .and_then(|preview_id| previews.take_cached_scan_result_at(preview_id, sources));

    let mut entries: Vec<VolumeDeleteEntry> = Vec::new();
    let mut total_bytes = 0u64;
    // Operation-scoped hardlink dedup. Shared across all top-level sources
    // so a hardlink that spans two different sources still counts once
    // (matches the local-FS walker's contract — `seen_inodes` in
    // `scan.rs::walk_dir_recursive`). Empty for backends without inode info.
    let mut seen_inodes: std::collections::HashSet<u64> = std::collections::HashSet::new();
    let tracker = Arc::new(VolumeScanTracker::new(state.progress_interval));
    let mut last_scan_emit = crate::rt::now();

    if let Some(scan) = cached_scan.as_ref() {
        log::debug!(
            "delete_volume_files_with_progress: reused cached scan for operation_id={}, files={}, bytes={}, per_path={}",
            operation_id,
            scan.file_count,
            scan.total_bytes,
            scan.per_path.len()
        );

        // Index cached per-path results by source path so we can look up
        // `top_level_is_directory` and `total_bytes` for each input source.
        let by_path: HashMap<AppPathBuf, &cmdr_fs::volume::CopyScanResult> =
            scan.per_path.iter().map(|(p, r)| (p.clone(), r)).collect();

        for source in sources {
            if state.intent().is_cancelled() {
                return Err(emit_stopped(
                    events,
                    state,
                    operation_id,
                    WriteOperationType::Delete,
                    None,
                ));
            }

            match by_path.get(source) {
                Some(per_path_scan) if !per_path_scan.top_level_is_directory => {
                    // Top-level file: size comes straight from the cache. No
                    // `is_directory` probe and no `list_directory` round-trip.
                    // No inode info on the cache-hit path (`CopyScanResult`
                    // doesn't carry it), so each top-level cached file is
                    // treated as a unique inode. Cross-source hardlinks at
                    // the top level aren't dedup'd; within-source recursion
                    // still dedupes via the walker's `seen_inodes`.
                    let size = per_path_scan.total_bytes;
                    // A delete's preview counts a selected link as one leaf of no bytes.
                    if size == 0 {
                        volume_loops::refuse_a_selected_link_back_up(volume.as_ref(), source, state).await?;
                    }
                    tracker.files_so_far.fetch_add(1, Ordering::Relaxed);
                    tracker.bytes_so_far.fetch_add(size, Ordering::Relaxed);
                    total_bytes += size;
                    entries.push(VolumeDeleteEntry {
                        path: source.clone(),
                        progress_bytes: size,
                        is_dir: false,
                        listed: Listed {
                            kind: EntryKind::File,
                            size: Some(size),
                            modified_at: per_path_scan.top_level_modified_at,
                        },
                    });
                }
                Some(_) => {
                    // Top-level dir per the preview: recurse via the oracle-aware
                    // walker. Any subtree that's open in another pane and
                    // watcher-fresh gets cache-fed inside the walker.
                    //
                    // ❌ Don't hand it `Some(Directory)` on the preview's word: a
                    // preview's top-level stat may follow a link (a copy's does,
                    // by design), so "directory" can be a link to one. The
                    // pre-check's probe and the parent listing answer link-aware;
                    // failing both, the walker asks `entry_kind`.
                    let result = scan_volume_recursive(
                        &volume,
                        volume_id,
                        source,
                        probed
                            .get(source)
                            .copied()
                            .or_else(|| listed_in_parent_listing(state, volume.as_ref(), volume_id, source)),
                        &mut entries,
                        &mut total_bytes,
                        &mut seen_inodes,
                        state,
                        events,
                        operation_id,
                        &tracker,
                    )
                    .await;
                    emit_cancelled_if_aborted(result, events, state, operation_id)?;
                }
                None => {
                    // Scan preview was non-volume (local-FS) or didn't include
                    // this source. Fall back to the no-preview shape for this
                    // path: the oracle-aware walker resolves the type.
                    //
                    // ❌ Don't "fix" the `None` here into a default. It looks
                    // like the bug this module's guardrails are about and is the
                    // opposite: forwarding `hint: None` is what makes
                    // `scan_volume_recursive` PROPAGATE a failed probe
                    // (`map_err(...)?`) instead of guessing. A `Some(File)`
                    // here would be the guess.
                    let result = scan_volume_recursive(
                        &volume,
                        volume_id,
                        source,
                        None,
                        &mut entries,
                        &mut total_bytes,
                        &mut seen_inodes,
                        state,
                        events,
                        operation_id,
                        &tracker,
                    )
                    .await;
                    emit_cancelled_if_aborted(result, events, state, operation_id)?;
                }
            }

            // Even on the all-files fast path, throttle a single scan-progress
            // emit per interval so the FE dialog shows movement during the
            // entry-list build. Without this the user sees "Scanning…" frozen
            // until the actual delete phase starts.
            if crate::rt::since(last_scan_emit) >= state.progress_interval {
                let files_done = tracker.files_so_far.load(Ordering::Relaxed);
                let dirs_done = tracker.dirs_so_far.load(Ordering::Relaxed);
                let bytes_done = tracker.bytes_so_far.load(Ordering::Relaxed);
                state.emit_progress_via_sink(
                    events,
                    WriteProgressEvent::new(
                        operation_id,
                        WriteOperationType::Delete,
                        WriteOperationPhase::Scanning,
                        None,
                        files_done,
                        0,
                        bytes_done,
                        0,
                    )
                    .with_scan_meta(Some(failed_path_text(source)), dirs_done, None),
                );
                state.scope().status().update(
                    operation_id,
                    WriteOperationPhase::Scanning,
                    None,
                    files_done,
                    0,
                    bytes_done,
                    0,
                );
                last_scan_emit = crate::rt::now();
            }
        }
    } else {
        for source in sources {
            // Oracle-first parent lookup: if the parent's listing is watched
            // (open in some pane), take the entry's kind and size from there
            // instead of probing the volume, which on MTP lists the parent and
            // on S3 costs a HEAD the cost estimate never counted. Falls through
            // to the trait probe when the oracle can't answer.
            // The pre-check's probe answered first, fresher than any listing.
            let parent_hint = probed
                .get(source)
                .copied()
                .or_else(|| listed_in_parent_listing(state, volume.as_ref(), volume_id, source));

            // Hand the hint (or the lack of one) straight to the walker: it
            // resolves an absent hint with a PROPAGATING probe and handles both
            // the directory and the top-level-file case. Resolving it here
            // instead would mean owning a second answer to the same question,
            // and the obvious way to write that second answer is
            // `.unwrap_or(false)`, which turns an unanswerable stat into a
            // confident "file". Then the entry goes in as `is_dir: false` with
            // zero bytes, so the dialog describes one file and no bytes for
            // what may be a whole tree, and the `delete` that follows acts on a
            // fact nobody established. A source that can't be stat'd fails that
            // item instead, which is the honest outcome and cheap to retry.
            let result = scan_volume_recursive(
                &volume,
                volume_id,
                source,
                parent_hint,
                &mut entries,
                &mut total_bytes,
                &mut seen_inodes,
                state,
                events,
                operation_id,
                &tracker,
            )
            .await;
            emit_cancelled_if_aborted(result, events, state, operation_id)?;
        }
    }

    let file_count = entries.iter().filter(|e| !e.is_dir).count();
    let dirs_count = entries.iter().filter(|e| e.is_dir).count();

    // Emit final scan progress (scan complete: tallies == totals)
    state.emit_progress_via_sink(
        events,
        WriteProgressEvent::new(
            operation_id,
            WriteOperationType::Delete,
            WriteOperationPhase::Scanning,
            None,
            file_count,
            file_count,
            total_bytes,
            total_bytes,
        )
        .with_scan_meta(None, dirs_count, None),
    );

    // Handle dry-run mode
    if config.dry_run {
        events.emit_dry_run_complete(DryRunResult {
            operation_id: operation_id.to_string(),
            operation_type: WriteOperationType::Delete,
            files_total: file_count,
            bytes_total: total_bytes,
            conflicts_total: 0,
            conflicts: Vec::new(),
            conflicts_sampled: false,
        });
        return Ok(());
    }

    // The walk asked each directory's device as it went; the mount table, read
    // once more right before anything is removed, also names a drive mounted
    // since and a Linux bind mount, whose device matches its parent's.
    super::super::mount_boundary::refuse_deleting_a_volume_mount(&*volume, sources, state).await?;

    // As the local walker: refused whole, while everything is still there.
    #[cfg(not(target_family = "wasm"))]
    {
        let items = entries.iter().map(|entry| &entry.path);
        super::unwritable_folders::refuse_what_cannot_go_on(&*volume, sources, items, state).await?;
    }

    state.endings.plan_removal(file_count, total_bytes);

    // Phase 2: Delete. Files first, then directories deepest-first.
    // entries are already in order: children before parents (due to recursive scan).
    // We process files first, then dirs in reverse order.
    let mut countdown = SourceCountdown::new(sources, &entries);
    let files: Vec<&VolumeDeleteEntry> = entries.iter().filter(|e| !e.is_dir).collect();
    FileDeletes {
        run: &run,
        volume_id,
        events,
        operation_id,
        countdown: &mut countdown,
        files_total: file_count,
        bytes_total: total_bytes,
        files_done: 0,
        bytes_done: 0,
        last_progress: crate::rt::now(),
    }
    .delete(&files)
    .await?;

    // The first folder that stayed for a reason nothing has told the person yet.
    let mut first_kept: Option<WriteOperationError> = None;
    // Delete directories (already in deepest-first order from scan_volume_recursive)
    for entry in entries.iter().filter(|e| e.is_dir) {
        // The cooperative boundary (delete phase, between dirs).
        if state.stop_or_park_async().await {
            return Err(emit_stopped(
                events,
                state,
                operation_id,
                WriteOperationType::Delete,
                None,
            ));
        }

        match run.delete_entry(&entry.path, entry.listed, Start::Now).await {
            // A folder already gone is as removed as one we took.
            Ok(removed @ (Removed::Deleted | Removed::AlreadyGone)) => {
                if removed == Removed::Deleted {
                    state.endings.folder_removed();
                }
                countdown.entry_done(events, operation_id, &entry.path, true)
            }
            Err(EntryStop::Cancelled) => {
                return Err(emit_stopped(
                    events,
                    state,
                    operation_id,
                    WriteOperationType::Delete,
                    None,
                ));
            }
            // A folder still holding something refuses, and stays; the rest still goes.
            // Deepest first, so the first such folder is the cause of any above it.
            Err(EntryStop::Failed { error, lost: None }) if error.transport_fault().is_none() => {
                countdown.entry_done(events, operation_id, &entry.path, false);
                if first_kept.is_none() && !state.stays_unreached_under(&failed_path_text(&entry.path)) {
                    let holds_items = still_holds_items(volume.as_ref(), &entry.path, &error).await;
                    let stop = EntryStop::Failed { error, lost: None };
                    let cause = stop.into_error(&entry.path, volume.as_ref());
                    first_kept = Some(folder_stayed(failed_path_text(&entry.path), holds_items, cause));
                }
            }
            // An outage that ended it, or a folder someone else swapped for
            // something else meanwhile: reported, ❌ never swallowed into a
            // delete that reads as complete.
            Err(stop) => return Err(stop.into_error(&entry.path, volume.as_ref())),
        }
    }

    // As the local walker: a folder that's still there was never deleted.
    if let Some(error) = first_kept {
        return Err(error);
    }

    emit_deleted(events, state, operation_id);

    Ok(())
}
