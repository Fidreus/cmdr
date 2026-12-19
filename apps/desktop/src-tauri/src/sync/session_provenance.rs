//! Who a session's run credits. A dialog a person opened is theirs; one an agent or an outside
//! client opened (`propose_sync`) remembers the plan it proposed, and the start credits that
//! proposer, or Ask Cmdr's mixed provenance when the person changed the plan since. The change
//! is a DIFF of the plan against the proposal (folders, mode, options, any row's action), never
//! a touch: a preset that lands back on the proposed plan is no edit. `DETAILS.md` § "Who a run
//! credits".

use cmdr_fs::app_path::AppPathBuf;
use cmdr_operation_log::types::Initiator;
use cmdr_sync::model::{CompareOptions, SyncMode};

use super::super::facts::Side;
use super::{State, SyncSessions};
use crate::ignore_poison::IgnorePoison;

/// How a dialog came to be, as the frontend relays it. `by` is the stamp an agent-opened
/// dialog carries (`User` for a person's own); `continues` names the session a preset replaced
/// when it re-opened the dialog on other folders, so the proposal outlives that swap.
#[derive(Debug, Clone)]
pub(crate) struct Opened {
    pub by: Initiator,
    pub continues: Option<String>,
}

#[cfg(test)]
impl Opened {
    /// A dialog a person opened themselves.
    pub(crate) fn own() -> Self {
        Self {
            by: Initiator::User,
            continues: None,
        }
    }
}

/// What a proposer asked for: the plan a dialog opened on, and who proposed it.
#[derive(Clone)]
pub(super) struct Proposal {
    proposer: Initiator,
    plan: PlanFacts,
}

/// The parts of a plan a person can change before starting, bar the rows' own picks.
#[derive(Clone, PartialEq)]
struct PlanFacts {
    left: (String, AppPathBuf),
    right: (String, AppPathBuf),
    mode: SyncMode,
    options: CompareOptions,
}

impl PlanFacts {
    fn of(left: &Side, right: &Side, mode: SyncMode, options: &CompareOptions) -> Self {
        Self {
            left: (left.volume_id.clone(), left.root.clone()),
            right: (right.volume_id.clone(), right.root.clone()),
            mode,
            options: options.clone(),
        }
    }
}

impl State {
    /// Who the run credits now: a person's own dialog is theirs, a proposal is its proposer's
    /// (`Initiator::after_review` when the plan differs from it now).
    pub(super) fn credited(&self) -> Initiator {
        let Some(proposal) = &self.proposal else {
            return Initiator::User;
        };
        let now = PlanFacts::of(&self.left, &self.right, self.mode, &self.options);
        let row_changed = self
            .compared
            .as_ref()
            .is_some_and(|c| c.pairs.iter().any(|(_, item)| item.action != item.default_action));
        proposal.proposer.after_review(now != proposal.plan || row_changed)
    }
}

impl SyncSessions {
    /// The proposal a session opened as `opened` carries: none for a person's own dialog;
    /// the one a replaced session held when a preset re-opened the dialog; else the plan it
    /// opened on, proposed by the stamp's initiator.
    pub(super) fn proposal_for(
        &self,
        opened: &Opened,
        left: &Side,
        right: &Side,
        mode: SyncMode,
        options: &CompareOptions,
    ) -> Option<Proposal> {
        if opened.by == Initiator::User {
            return None;
        }
        let inherited = opened
            .continues
            .as_deref()
            .and_then(|id| self.get(id).ok())
            .and_then(|replaced| replaced.state.lock_ignore_poison().proposal.clone());
        Some(inherited.unwrap_or_else(|| Proposal {
            proposer: opened.by,
            plan: PlanFacts::of(left, right, mode, options),
        }))
    }
}
