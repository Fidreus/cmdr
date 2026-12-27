//! Who a session's run credits. A dialog a person opened is theirs. One a proposer opened
//! (`propose_sync`) points at a [`Proposal`] the BACKEND holds, recorded when the tool ran: who
//! proposed it and the plan it proposed. The start credits that proposer, or Ask Cmdr's mixed
//! provenance when the person changed the plan since. The change is a DIFF of the plan against
//! the proposal (folders, mode, options, any row's action), never a touch: a preset that lands
//! back on the proposed plan is no edit. There is no chain between sessions: every session a
//! dialog opens names the same proposal id, so a failed open, a replaced session, or two opens
//! at once can't lose it. `DETAILS.md` § "Who a run credits".

use cmdr_fs::volume::VolumeId;
use std::collections::VecDeque;
use std::sync::{Arc, Mutex};

use cmdr_fs::app_path::AppPathBuf;
use cmdr_operation_log::types::Initiator;
use cmdr_sync::model::{CompareOptions, SyncMode};

use super::super::facts::Side;
use super::{State, SyncSessions};
use crate::ignore_poison::IgnorePoison;

/// The most proposals the app holds: the oldest goes first. A dialog whose proposal went credits
/// the outside client ([`Provenance::Unresolved`]), the fail-closed answer.
const MAX_PROPOSALS: usize = 32;

/// What the dialog's `sync_open` points at: nothing for a person's own, or a proposal id.
pub(crate) type ProposalId = String;

/// The option keys a proposer named. The others come from the person's remembered settings, so
/// the proposal can't speak for them: their baseline is what the first open carried.
#[derive(Debug, Clone, Copy, Default)]
pub(crate) struct NamedKeys {
    pub by: bool,
    pub subfolders: bool,
    pub include_hidden: bool,
    pub filter: bool,
}

/// A plan proposed by an agent or an outside client.
pub(crate) struct Proposal {
    proposer: Initiator,
    left: (VolumeId, AppPathBuf),
    right: (VolumeId, AppPathBuf),
    mode: SyncMode,
    /// The options the proposer gave, and which keys it named.
    proposed: CompareOptions,
    named: NamedKeys,
    /// The options the dialog first opened with: the baseline for the keys nobody named.
    opened_with: Mutex<Option<CompareOptions>>,
}

impl Proposal {
    pub(crate) fn new(
        proposer: Initiator,
        left: (VolumeId, AppPathBuf),
        right: (VolumeId, AppPathBuf),
        mode: SyncMode,
        proposed: CompareOptions,
        named: NamedKeys,
    ) -> Self {
        Self {
            proposer,
            left,
            right,
            mode,
            proposed,
            named,
            opened_with: Mutex::new(None),
        }
    }

    /// Notes the options a dialog opened with, the first time only.
    fn note_opened(&self, options: &CompareOptions) {
        self.opened_with
            .lock_ignore_poison()
            .get_or_insert_with(|| options.clone());
    }

    /// The options the proposal stands for: what the dialog first opened with, with the keys the
    /// proposer named at the proposer's values.
    fn baseline_options(&self) -> Option<CompareOptions> {
        let mut baseline = self.opened_with.lock_ignore_poison().clone()?;
        if self.named.by {
            baseline.by = self.proposed.by;
        }
        if self.named.subfolders {
            baseline.subfolders = self.proposed.subfolders;
        }
        if self.named.include_hidden {
            baseline.include_hidden = self.proposed.include_hidden;
        }
        if self.named.filter {
            baseline.filter = self.proposed.filter.clone();
        }
        Some(baseline)
    }

    fn differs_from(&self, state: &State) -> bool {
        let here = |side: &Side| (side.volume_id.clone(), side.root.clone());
        here(&state.left) != self.left
            || here(&state.right) != self.right
            || state.mode != self.mode
            || self
                .baseline_options()
                .is_some_and(|baseline| baseline != state.options)
    }
}

/// How a session's run is credited.
pub(super) enum Provenance {
    /// A dialog a person opened themselves.
    Own,
    /// A dialog a proposer opened.
    Proposed(Arc<Proposal>),
    /// The dialog named a proposal the backend doesn't hold (evicted, or never made): the webview
    /// can only point at one, so this credits the outside client, ❌ never the person.
    Unresolved,
}

impl State {
    /// Who the run credits now: a person's own dialog is theirs, a proposal is its proposer's
    /// (`Initiator::after_review` when the plan differs from it now).
    pub(super) fn credited(&self) -> Initiator {
        let proposal = match &self.provenance {
            Provenance::Own => return Initiator::User,
            Provenance::Unresolved => return Initiator::AiClient,
            Provenance::Proposed(proposal) => proposal,
        };
        let row_changed = self
            .compared
            .as_ref()
            .is_some_and(|c| c.pairs.iter().any(|(_, item)| item.action != item.default_action));
        proposal
            .proposer
            .after_review(proposal.differs_from(self) || row_changed)
    }
}

/// The proposals the app holds, newest last.
#[derive(Default)]
pub(super) struct Proposals(Mutex<VecDeque<(ProposalId, Arc<Proposal>)>>);

impl SyncSessions {
    /// Records what a proposer asked for and answers the id its dialog carries.
    pub(crate) fn propose(&self, proposal: Proposal) -> ProposalId {
        let id = uuid::Uuid::new_v4().to_string();
        let mut held = self.proposals.0.lock_ignore_poison();
        held.push_back((id.clone(), Arc::new(proposal)));
        while held.len() > MAX_PROPOSALS {
            held.pop_front();
        }
        id
    }

    /// The provenance of a session opened under `proposal`, noting the options it opened with.
    pub(super) fn provenance_of(&self, proposal: Option<&str>, options: &CompareOptions) -> Provenance {
        let Some(id) = proposal else {
            return Provenance::Own;
        };
        let held = self.proposals.0.lock_ignore_poison();
        match held.iter().find(|(held_id, _)| held_id == id) {
            Some((_, proposal)) => {
                proposal.note_opened(options);
                Provenance::Proposed(Arc::clone(proposal))
            }
            None => Provenance::Unresolved,
        }
    }
}
