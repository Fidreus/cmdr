//! What an operation answers by itself because nobody will be there to ask
//! (`types::StartAnswers`, an agent's start), and what its walks leave out as
//! protected.
//!
//! [`answers`](WriteOperationState::answers) is `None` for a person's operation,
//! which asks as it always has. Every place that would park on a person reads it
//! first: the refused-name prompt, the Locked question, the sources-gone
//! question, and each clash dispatcher's Stop arm (`conflict::without_a_person`).
//!
//! [`protected`](WriteOperationState::protected) is the host's protected-entries
//! check, set only for an agent's copy, move, or compress: every walk the transfer
//! makes asks it of each folder it enters and each file it lands, where it sits
//! and where it would land, and a move that renames walks its tree with it first
//! ([`rename_must_not_carry`](WriteOperationState::rename_must_not_carry)).

use super::super::types::StartAnswers;
use super::WriteOperationState;

impl WriteOperationState {
    /// Set what this operation answers by itself. Chained before wrapping the
    /// state in an `Arc`.
    pub(crate) fn answering(mut self, answers: Option<StartAnswers>) -> Self {
        self.answers = answers;
        self
    }

    /// Leaves out what the host's protected-entries check names, for an
    /// operation started with answers. A copy's and a compress's starts chain it
    /// after [`answering`](Self::answering). Every move's start chains it too: a move that
    /// copies (across volumes or filesystems) sweeps a ledger, so a left-out child stays in its
    /// source folder, and a move that renames refuses instead
    /// ([`rename_must_not_carry`](Self::rename_must_not_carry)).
    pub(crate) fn leaving_out_protected(mut self) -> Self {
        if self.answers.is_some() {
            self.protected = self.scope().host().protected_entries().cloned();
        }
        self
    }

    /// The check an agent's RENAME walks its whole tree with before it moves anything, and which
    /// of its two questions it still asks (`crate::carried_protected`): a rename can't leave a
    /// protected child behind, so a hit refuses. `None` for a person's operation, and for an
    /// agent's whose answers carry a person's yes to both kinds of ground.
    pub(crate) fn rename_must_not_carry(
        &self,
    ) -> Option<(
        &dyn super::super::host::ProtectedEntries,
        crate::carried_protected::Judge,
    )> {
        let judge = crate::carried_protected::Judge::before_a_rename(self.answers)?;
        Some((self.protected.as_deref()?, judge))
    }

    /// The check each entry's LANDING is judged by in an agent's copy or move: `None` for a
    /// person's operation, and for an agent's whose answers carry a person's yes to landing in
    /// protected ground (`StartAnswers::lands_protected`).
    pub(crate) fn landing_check(&self) -> Option<&dyn super::super::host::ProtectedEntries> {
        match self.answers {
            Some(answers) if !answers.lands_protected => self.protected.as_deref(),
            _ => None,
        }
    }
}

impl WriteOperationState {
    /// Whether a folder meeting a same-named folder on a move is skipped as a clash instead of
    /// merged: what the start's answers say (`StartAnswers::skips_folder_merges`), ❌ never
    /// inferred from their being there. A person's move has no answers and merges as it always
    /// has: a merge's one row names a folder that also holds files the move never touched, so it
    /// voids the undo (`DirectoryMerge`).
    pub(crate) fn skips_folder_merges(&self) -> bool {
        self.answers.is_some_and(|answers| answers.skips_folder_merges)
    }

    /// Whether this operation was told it's fully rollbackable, so every act that would end
    /// that is refused BEFORE it's made (`StartAnswers::requires_rollbackable`).
    pub(crate) fn requires_rollbackable(&self) -> bool {
        self.answers.is_some_and(|answers| answers.requires_rollbackable)
    }
}
