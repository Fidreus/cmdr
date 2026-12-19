//! Taking back the rows a staged write recorded for a source it then left alone.
//!
//! A local move across filesystems copies into a staging folder and records each file where it
//! will LIVE; the move into place comes later, and a clash found there can still end in a Skip.
//! Those rows then name a destination that holds somebody else's file, so they're taken back,
//! with the tree summary they counted in, in ONE transaction (`DETAILS.md` § "A staged write
//! records where the file will LIVE").

use rusqlite::{Connection, OptionalExtension};

use crate::store::{OperationLogStoreError, find_dir};
use crate::tree::summary::{FACT_COLUMNS, RowFacts, map_facts};
use crate::types::RowRole;

use super::tree_summary::SummaryBatch;
use super::{JournalItem, OperationLogWriter, WriteMessage, writer_gone};
use crate::types::OperationId;
use std::sync::mpsc;

/// A source item a staged write's rows are named by: the item itself and everything under it.
/// What [`OperationLogWriter::retract_source`] takes back.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct SourceItem {
    /// The volume the item is on.
    pub(crate) volume_id: String,
    /// The parent directory path of the item, spelled as a row's `source_dir` is.
    pub(crate) dir: String,
    /// The item's leaf name.
    pub(crate) name: String,
}

impl SourceItem {
    pub(crate) fn new(volume_id: &str, dir: &str, name: &str) -> Self {
        Self {
            volume_id: volume_id.into(),
            dir: dir.into(),
            name: name.into(),
        }
    }

    /// The path text the item's own folder spells: where its children's rows have their `source_dir`.
    fn path_text(&self) -> String {
        crate::store::join_leaf_text(&self.dir, &self.name)
    }

    /// Whether `item`'s row is this item's own or one under it, by the spelling the rows carry
    /// (the DB side matches the same way, by interned folder).
    pub(crate) fn covers(&self, item: &JournalItem) -> bool {
        if item.source_volume_id != self.volume_id {
            return false;
        }
        if item.source_dir == self.dir && item.source_name == self.name {
            return true;
        }
        let own = self.path_text();
        let own = own.trim_end_matches('/');
        item.source_dir
            .strip_prefix(own)
            .is_some_and(|rest| rest.is_empty() || rest.starts_with('/'))
    }
}

/// How many rows a retraction took back, per role.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub(crate) struct RetractedRows {
    /// `rollback_unit` rows taken back.
    pub(crate) rollback_unit: u64,
    /// `search_only` rows taken back.
    pub(crate) search_only: u64,
}

impl OperationLogWriter {
    /// Take back every row of `op_id` named by `source` or by anything under it, in ONE
    /// transaction with the tree-summary change those rows made (a staged write recorded
    /// them where the file would live, and it never got there). Queued behind every row
    /// already sent, so it sees them. Blocks for the reply: `Err` means the rows may still
    /// be there, and the caller must not claim they aren't.
    pub(crate) fn retract_source(
        &self,
        op_id: &OperationId,
        source: SourceItem,
    ) -> Result<RetractedRows, OperationLogStoreError> {
        let (tx, rx) = mpsc::channel();
        self.send(WriteMessage::RetractSource {
            op_id: op_id.to_string(),
            source,
            reply: tx,
        })?;
        rx.recv().map_err(writer_gone)?
    }
}

/// Delete every row of `op_id` that `source` names, or something under it, and move the
/// summary by exactly those rows. Nothing named is a success: `Ok` with zero counts.
///
/// A row is under `source` when its source folder is the item's own folder or any folder below
/// it (found by the interned folder tree, ❌ never by path text, so a case twin or a root's
/// spelling matches the way recording matched it), or when it names the item itself.
pub(super) fn apply_retract_source(
    conn: &mut Connection,
    op_id: &str,
    source: &SourceItem,
) -> Result<RetractedRows, OperationLogStoreError> {
    retract(conn, op_id, source)
        .inspect_err(|e| log::warn!(target: "operation_log", "retract_source({op_id}) failed: {e}"))
}

fn retract(conn: &mut Connection, op_id: &str, source: &SourceItem) -> Result<RetractedRows, OperationLogStoreError> {
    let tx = conn.unchecked_transaction()?;
    let facts = rows_under(&tx, op_id, source)?;
    let mut taken = RetractedRows::default();
    if facts.is_empty() {
        return Ok(taken);
    }
    let mut summary = SummaryBatch::begin(&tx, op_id);
    {
        let mut delete = tx.prepare_cached("DELETE FROM operation_items WHERE op_id = ?1 AND seq = ?2")?;
        for row in &facts {
            delete.execute(rusqlite::params![op_id, row.seq])?;
            summary.add_removed(row);
            match row.row_role {
                RowRole::RollbackUnit => taken.rollback_unit += 1,
                RowRole::SearchOnly => taken.search_only += 1,
            }
        }
    }
    summary.finish(&tx, op_id);
    tx.commit()?;
    Ok(taken)
}

fn rows_under(conn: &Connection, op_id: &str, source: &SourceItem) -> Result<Vec<RowFacts>, OperationLogStoreError> {
    let parent = find_dir(conn, &source.volume_id, &source.dir)?;
    let own_folder = find_dir(conn, &source.volume_id, &source.path_text())?;
    let sql = format!(
        "WITH RECURSIVE below(id) AS (
             SELECT ?2
             UNION ALL
             SELECT d.dir_id FROM dirs d JOIN below ON d.parent_dir_id = below.id
         )
         SELECT {FACT_COLUMNS} FROM operation_items
         WHERE op_id = ?1
           AND (source_dir_id IN (SELECT id FROM below) OR (source_dir_id = ?3 AND source_name = ?4))
         ORDER BY seq"
    );
    let mut stmt = conn.prepare(&sql)?;
    let mut rows = stmt.query(rusqlite::params![op_id, own_folder, parent, source.name])?;
    let mut out = Vec::new();
    while let Some(row) = rows.next()? {
        out.push(map_facts(row)?);
    }
    Ok(out)
}

/// Delete the folder rows a retraction left empty (no files in them, no folder below them, no
/// DIR row of their own), walking up, and take each from its parent's `child_dirs`: what a
/// from-scratch aggregate of the surviving rows has no row for.
pub(super) fn prune_emptied_folders(
    conn: &Connection,
    op_id: &str,
    placements: &[i64],
) -> Result<(), OperationLogStoreError> {
    for &start in placements {
        let mut current = Some(start);
        while let Some(dir_id) = current {
            let row: Option<(Option<i64>, i64, i64, Option<i64>)> = conn
                .prepare_cached(
                    "SELECT parent_dir_id, child_dirs, direct_files, self_seq
                     FROM operation_tree_dirs WHERE op_id = ?1 AND dir_id = ?2",
                )?
                .query_row(rusqlite::params![op_id, dir_id], |r| {
                    Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?))
                })
                .optional()?;
            let Some((parent, 0, 0, None)) = row else { break };
            conn.prepare_cached("DELETE FROM operation_tree_dirs WHERE op_id = ?1 AND dir_id = ?2")?
                .execute(rusqlite::params![op_id, dir_id])?;
            if let Some(parent) = parent {
                conn.prepare_cached(
                    "UPDATE operation_tree_dirs SET child_dirs = child_dirs - 1 WHERE op_id = ?1 AND dir_id = ?2",
                )?
                .execute(rusqlite::params![op_id, parent])?;
            }
            current = parent;
        }
    }
    Ok(())
}
