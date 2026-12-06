//! A person's pick for a row: the plan's rules, the cascade, and the mode switch a
//! pick the current mode can't take asks for. `DETAILS.md` § "Sessions".

use cmdr_sync::model::{ItemId, PlanAction, SyncPairs};
use cmdr_sync::plan::{mode_for_action, replan_keeping_changes, set_action};
use cmdr_sync::view::SyncRowRange;

use super::super::error::SyncError;
use super::super::steps::{is_reserved, reserve_set_aside};
use super::super::wire::SyncActionChanged;
use super::{State, SyncSessions};
use crate::ignore_poison::IgnorePoison;

impl SyncSessions {
    /// The person's action for a row of comparison `generation` (`None`: back to
    /// the plan's), cascading as `plan::set_action` does. A pick the mode can't take
    /// switches to the least permissive mode that does (`plan::mode_for_action`):
    /// the rows re-plan for it, every row the person changed kept, the generation
    /// bumped, and then the pick lands. Answers the visible rows it touched and the
    /// mode; `StaleRows` when the rows were rebuilt since.
    pub(crate) fn set_action(
        &self,
        id: &str,
        generation: u32,
        item: u32,
        action: Option<PlanAction>,
    ) -> Result<SyncActionChanged, SyncError> {
        let session = self.get(id)?;
        let mut guard = session.state.lock_ignore_poison();
        let State {
            compared,
            mode,
            generation: current,
            ..
        } = &mut *guard;
        if compared.is_some() && *current != generation {
            return Err(SyncError::StaleRows);
        }
        let c = compared.as_mut().ok_or(SyncError::NotReady)?;
        let item = c.view.item(item).ok_or(SyncError::UnknownItem)?;
        if is_reserved(&c.pairs, &c.left, &c.right, item) {
            return Err(SyncError::SetAsideFolder);
        }
        let action = action.unwrap_or(c.pairs.get(item).default_action);
        let refused = |refusal| SyncError::ActionRefused { refusal };
        let switch = mode_for_action(&c.pairs, *mode, item, action).map_err(refused)?;
        if let Some(wider) = switch {
            replan_keeping_changes(&mut c.pairs, wider);
            reserve_set_aside(&mut c.pairs, &c.left, &c.right);
            c.view.refresh(&c.pairs, &c.left, &c.right);
            *mode = wider;
            *current = current.wrapping_add(1);
        }
        let ancestors = ancestors(&c.pairs, item);
        let before: Vec<PlanAction> = ancestors.iter().map(|&a| c.pairs.get(a).action).collect();
        set_action(&mut c.pairs, *mode, item, action).map_err(refused)?;
        let changed = if switch.is_some() {
            SyncRowRange {
                from: 0,
                to: c.total_rows(),
            }
        } else {
            // The highest folder a copy pulled along, else the row itself.
            let top = ancestors
                .iter()
                .zip(before)
                .rev()
                .find(|(a, was)| c.pairs.get(**a).action != *was)
                .map_or(item, |(a, _)| *a);
            c.view.span(top, item)
        };
        Ok(SyncActionChanged {
            changed,
            total_rows: c.total_rows(),
            generation: *current,
            mode: *mode,
            mode_changed: switch.is_some(),
        })
    }
}

/// `item`'s folders, nearest first.
fn ancestors(pairs: &SyncPairs, item: ItemId) -> Vec<ItemId> {
    let mut chain = Vec::new();
    let mut next = pairs.get(item).parent;
    while let Some(id) = next {
        chain.push(id);
        next = pairs.get(id).parent;
    }
    chain
}
