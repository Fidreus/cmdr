//! What the writer thread logs about its own work: messages by kind, summed every few seconds.

use super::WriteMessage;
use cmdr_fs::pluralize::{pluralize, pluralize_with};
use std::time::Instant;

/// Snapshot of cumulative counters, used to compute per-interval deltas.
#[derive(Clone, Default)]
pub(super) struct StatsSnapshot {
    pub(super) total: u64,
    insert_entries: u64,
    upsert_entry: u64,
    move_entry: u64,
    delete_entry: u64,
    delete_subtree: u64,
    propagate_delta: u64,
    compute_aggregates: u64,
    compute_partial: u64,
    flush: u64,
    other: u64,
}

/// Diagnostic counters for writer thread logging.
pub(super) struct WriterStats {
    pub(super) current: StatsSnapshot,
    previous: StatsSnapshot,
    last_summary: Instant,
}

impl WriterStats {
    pub(super) fn new() -> Self {
        Self {
            current: StatsSnapshot::default(),
            previous: StatsSnapshot::default(),
            last_summary: Instant::now(),
        }
    }

    pub(super) fn record(&mut self, msg: &WriteMessage) {
        self.current.total += 1;
        match msg {
            WriteMessage::InsertEntriesV2(_) | WriteMessage::InsertSubtreeEntries(_) => {
                self.current.insert_entries += 1;
            }
            WriteMessage::UpsertEntryV2 { .. } => self.current.upsert_entry += 1,
            WriteMessage::MoveEntryV2 { .. } => self.current.move_entry += 1,
            WriteMessage::DeleteEntryById(_) => self.current.delete_entry += 1,
            WriteMessage::DeleteSubtreeById(_) | WriteMessage::DeleteDescendantsById(_) => {
                self.current.delete_subtree += 1;
            }
            WriteMessage::PropagateDeltaById { .. } | WriteMessage::PropagateMinSubtreeEpoch(_) => {
                self.current.propagate_delta += 1;
            }
            WriteMessage::ComputeAllAggregates { .. } | WriteMessage::ComputeSubtreeAggregates { .. } => {
                self.current.compute_aggregates += 1;
            }
            WriteMessage::ComputePartialAggregates { .. } => self.current.compute_partial += 1,
            WriteMessage::Flush(_) => self.current.flush += 1,
            _ => self.current.other += 1,
        }
    }

    /// Log a summary if at least 5 seconds have passed since the last one.
    ///
    /// Shows per-interval deltas as the primary info, with cumulative total in brackets.
    /// Only non-zero delta categories are included to keep the message concise.
    pub(super) fn maybe_log_summary(&mut self) {
        let elapsed = self.last_summary.elapsed();
        if elapsed.as_secs() < 5 || self.current.total == 0 {
            return;
        }

        let delta_total = self.current.total - self.previous.total;
        if delta_total == 0 {
            self.last_summary = Instant::now();
            return;
        }

        // (singular, plural, count). Pluralizing per row keeps the "+1 insert"
        // / "+5 inserts" form natural; baking `+s` everywhere reads as "+1 inserts".
        let deltas: &[(&str, &str, u64)] = &[
            (
                "insert",
                "inserts",
                self.current.insert_entries - self.previous.insert_entries,
            ),
            (
                "upsert",
                "upserts",
                self.current.upsert_entry - self.previous.upsert_entry,
            ),
            ("move", "moves", self.current.move_entry - self.previous.move_entry),
            (
                "delete",
                "deletes",
                self.current.delete_entry - self.previous.delete_entry,
            ),
            (
                "delete_subtree",
                "delete_subtrees",
                self.current.delete_subtree - self.previous.delete_subtree,
            ),
            (
                "propagation",
                "propagations",
                self.current.propagate_delta - self.previous.propagate_delta,
            ),
            (
                "aggregate",
                "aggregates",
                self.current.compute_aggregates - self.previous.compute_aggregates,
            ),
            (
                "partial aggregate",
                "partial aggregates",
                self.current.compute_partial - self.previous.compute_partial,
            ),
            ("flush", "flushes", self.current.flush - self.previous.flush),
            ("other", "others", self.current.other - self.previous.other),
        ];

        let parts: Vec<String> = deltas
            .iter()
            .filter(|(_, _, count)| *count > 0)
            .map(|(singular, plural, count)| pluralize_with(*count, singular, plural))
            .collect();

        let breakdown = if parts.is_empty() {
            String::new()
        } else {
            format!(" ({})", parts.join(", "))
        };

        log::debug!(
            target: "cmdr_index::indexing::writer",
            "Writer: +{}{breakdown} in {:.1}s [{} total]",
            pluralize(delta_total, "msg"),
            elapsed.as_secs_f64(),
            self.current.total,
        );

        self.previous = self.current.clone();
        self.last_summary = Instant::now();
    }
}
