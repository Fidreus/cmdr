//! Which top-level sources of a volume delete are done.

use std::collections::HashMap;

use cmdr_fs::app_path::{AppPath, AppPathBuf};
use cmdr_operation_log::types::OperationId;

use super::super::event_sinks::OperationEventSink;
use super::super::transfer::volume::failed_path_text;
use super::super::types::{SourceItemOutcome, WriteSourceItemDoneEvent};
use super::volume_scan::VolumeDeleteEntry;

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
    pub(super) fn new(sources: &[AppPathBuf], entries: &[VolumeDeleteEntry]) -> Self {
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
