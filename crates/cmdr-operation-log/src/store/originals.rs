//! What a compress packed: one `operation_originals` row per original, and how many there
//! are (`operations.originals_total`). The undo reads them to prove every original is still
//! in place before it deletes the archive (`rollback/originals.rs`; `DETAILS.md` § "A
//! compress's originals must still be there").
//!
//! A table of its own, ❌ never `operation_items` rows: the originals aren't something the
//! operation changed, so the history's tree, name search, and the reversal's own stream
//! must not meet them. The writer's half is `writer/originals.rs`.

use rusqlite::{Connection, OptionalExtension};

use super::{OperationLogStoreError, decode};
use crate::types::EntryType;

/// One original as its row stores it, its folder still interned.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct OriginalRow {
    /// Its position in the archive's plan, from 0.
    pub(crate) seq: i64,
    pub(crate) entry_type: EntryType,
    pub(crate) dir_id: i64,
    pub(crate) name: String,
    pub(crate) size: Option<i64>,
    pub(crate) mtime: Option<i64>,
}

/// How many originals `op_id` says it packed, `None` when it never said: every operation
/// but a compress, and every compress journaled before originals were kept.
pub(crate) fn read_originals_total(conn: &Connection, op_id: &str) -> Result<Option<u64>, OperationLogStoreError> {
    let total: Option<Option<i64>> = conn
        .prepare_cached("SELECT originals_total FROM operations WHERE op_id = ?1")?
        .query_row(rusqlite::params![op_id], |row| row.get(0))
        .optional()?;
    Ok(total.flatten().and_then(|total| u64::try_from(total).ok()))
}

/// A page of `op_id`'s originals in `seq` order, those after `after_seq` (`-1` for the
/// first page), so a compress of a million files never sits in memory whole.
pub(crate) fn read_originals_page(
    conn: &Connection,
    op_id: &str,
    after_seq: i64,
    limit: u32,
) -> Result<Vec<OriginalRow>, OperationLogStoreError> {
    let mut stmt = conn.prepare_cached(
        "SELECT seq, entry_type, dir_id, name, size, mtime FROM operation_originals
         WHERE op_id = ?1 AND seq > ?2 ORDER BY seq ASC LIMIT ?3",
    )?;
    let mut rows = stmt.query(rusqlite::params![op_id, after_seq, limit])?;
    let mut page = Vec::new();
    while let Some(row) = rows.next()? {
        page.push(OriginalRow {
            seq: row.get(0)?,
            entry_type: decode(row.get(1)?, EntryType::from_token, "entry_type")?,
            dir_id: row.get(2)?,
            name: row.get(3)?,
            size: row.get(4)?,
            mtime: row.get(5)?,
        });
    }
    Ok(page)
}
