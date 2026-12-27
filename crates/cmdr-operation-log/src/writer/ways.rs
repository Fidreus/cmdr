//! The writer's half of where a transfer's folders really were (`store/ways.rs`).

use rusqlite::Connection;

use super::{OperationLogWriter, WriteMessage};
use crate::store::{Way, ways};
use crate::types::OperationId;

impl OperationLogWriter {
    /// Notes `ways` on `op_id`'s row. Doesn't wait. One that never lands leaves the undo as strict as
    /// for an operation from before these were kept.
    pub(crate) fn record_ways(&self, op_id: &OperationId, ways: Vec<Way>) {
        if let Err(e) = self.send(WriteMessage::RecordWays(op_id.clone(), ways)) {
            log::warn!(target: "operation_log", "record_ways({op_id}) failed: {e}");
        }
    }
}

pub(super) fn apply(conn: &Connection, op_id: &OperationId, ways: &[Way]) {
    let noted = conn.execute(
        "UPDATE operations SET ways = ?2 WHERE op_id = ?1",
        rusqlite::params![op_id, ways::encode(ways)],
    );
    if let Err(e) = noted {
        log::warn!(target: "operation_log", "record_ways({op_id}) failed: {e}");
    }
}
