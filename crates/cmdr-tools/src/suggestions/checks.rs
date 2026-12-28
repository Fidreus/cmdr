//! What a `propose_suggestions` call goes through before its first write, over whatever facts and volumes a caller holds.

use std::sync::Arc;

use cmdr_agent_tools::place::VolumeFacts;
use cmdr_fs::volume::{Volume, VolumeId};
use serde_json::Value;

use super::input::{PlanRefusal, PlannedSweep, check_own_names, plan_sweep};

/// Everything a call goes through before the first write: its shape, its places over `facts`, its names, and one
/// stat per hand-listed source through the volume `registered` answers.
pub(super) async fn plan_over(
    params: &Value,
    now: i64,
    facts: &VolumeFacts,
    registered: impl Fn(&VolumeId) -> Option<Arc<dyn Volume>>,
) -> Result<PlannedSweep, PlanRefusal> {
    let mut planned = plan_sweep(params, now, facts)?;
    check_own_names(&planned, &registered)?;
    // Off the database thread: it's volume I/O, bounded by its own deadline.
    super::snapshot::freeze_named_sources(&mut planned, &registered).await;
    Ok(planned)
}
