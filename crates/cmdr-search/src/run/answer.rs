//! A live run folded into one answer, for a caller that can't listen: an agent's tool call is one
//! request and one reply, so the rows that had arrived and how the run ended travel together.
//! The host folds a run's events into it (desktop: `search/live/collect.rs`); the tool that
//! shapes it for a model reads it (`cmdr-agent-tools`).

use super::state::{SearchRunCoverage, SearchRunError};
use crate::types::SearchResultEntry;
use cmdr_fs::volume::VolumeId;

/// How a folded run ended, from the point of view of whoever was waiting.
#[derive(Debug, Clone)]
pub enum AnswerEnding {
    /// The run reached its terminal state in time, and said what it couldn't
    /// cover. `SearchRunCoverage::walk` still decides whether the list is
    /// complete.
    Settled(Box<SearchRunCoverage>),
    /// The wait ran out first. The rows are real and the count is honest for
    /// what had been searched; the walk is still going, so both are a lower
    /// bound and the same search again continues from here.
    StillWalking,
    /// The run couldn't run at all: an unusable query, or an index that won't
    /// open.
    Failed {
        /// Typed, word-free classification. Branch on this.
        error: SearchRunError,
        /// The sentence to show, rendered backend-side like the engine's.
        message: String,
    },
}

/// One live search, as a single answer.
#[derive(Debug, Clone)]
pub struct LiveAnswer {
    /// The ONE volume routing picked.
    pub target_volume_id: VolumeId,
    /// The rows, in arrival order: the index's half, then the walk's. Empty for
    /// a count-only run.
    pub entries: Vec<SearchResultEntry>,
    /// Every match, including the ones past the row cap.
    pub match_count: u32,
    /// Directories the walk turned up. Zero when nothing had to be walked, which
    /// is how a caller tells an index-served answer from a walked one.
    pub dirs_found: u64,
    /// How the run ended.
    pub ending: AnswerEnding,
}
