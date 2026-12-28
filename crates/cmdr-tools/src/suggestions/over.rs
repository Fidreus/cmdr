//! `propose_suggestions` over a test's own world: its facts, its volume, its index, and its store.

use std::sync::Arc;

use cmdr_agent_tools::place::VolumeFacts;
use cmdr_fs::volume::Volume;
use cmdr_operation_log::types::Initiator;
use cmdr_suggested_ops::SelectorIndex;
use serde_json::Value;

use super::checks::plan_over;
use super::propose::{answer_of, apply_planned_sweep, plan_refusal_content};
use crate::{ToolError, ToolResult};

/// [`propose_in_thread`](super::propose::propose_in_thread) over facts, volumes, an index, and a store of the caller's own, at `now`: the same plan, the
/// same write, and the same answers, with no app.
pub(crate) async fn propose_over(
    db_path: &std::path::Path,
    conversation_id: i64,
    params: &Value,
    world: &ProposeWorld<'_>,
) -> ToolResult {
    let planned = match plan_over(params, world.now, world.facts, |_| Some(Arc::clone(world.volume))).await {
        Ok(planned) => planned,
        Err(refusal) => return Ok(plan_refusal_content(&refusal)),
    };
    let conn = cmdr_main_db::open_write_connection(db_path).map_err(|e| ToolError::internal(e.to_string()))?;
    answer_of(apply_planned_sweep(
        &conn,
        world.index,
        planned,
        Some(conversation_id),
        Initiator::Agent,
        world.now,
    ))
}

/// What [`propose_over`] checks a call against.
pub(crate) struct ProposeWorld<'a> {
    /// Unix seconds: what an age predicate counts from.
    pub now: i64,
    pub facts: &'a VolumeFacts,
    /// The one volume every source is on.
    pub volume: &'a Arc<dyn Volume>,
    pub index: &'a (dyn SelectorIndex + Sync),
}
