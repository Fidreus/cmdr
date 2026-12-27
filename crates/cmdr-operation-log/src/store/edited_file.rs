//! Which file an edit is about: `OperationRow::edited_file`.

use rusqlite::{Connection, OptionalExtension as _};

use super::OperationLogStoreError;
use crate::types::OperationId;

/// The one file of an edit, or `None` when its row is gone.
pub(super) fn of(conn: &Connection, op_id: &OperationId) -> Result<Option<String>, OperationLogStoreError> {
    let mut stmt =
        conn.prepare_cached("SELECT source_name FROM operation_items WHERE op_id = ?1 ORDER BY seq LIMIT 1")?;
    let name: Option<String> = stmt.query_row(rusqlite::params![op_id], |row| row.get(0)).optional()?;
    Ok(name.map(|name| cmdr_fs::app_path::shown_name(&name).into_owned()))
}
