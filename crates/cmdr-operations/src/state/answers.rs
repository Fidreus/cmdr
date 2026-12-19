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
//! check, set only for an agent's copy or compress: every walk the transfer
//! makes asks it of each folder it enters and each file it lands.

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
    /// after [`answering`](Self::answering); ❌ never a move's, which can't leave
    /// a child behind cleanly (a same-filesystem move renames the whole folder).
    pub(crate) fn leaving_out_protected(mut self) -> Self {
        if self.answers.is_some() {
            self.protected = self.scope().host().protected_entries().cloned();
        }
        self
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
