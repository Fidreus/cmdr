//! A live run folded into one answer, for a caller that can't listen: an agent's tool call is one
//! request and one reply, so the rows that had arrived and how the run ended travel together.
//! The host folds a run's events into it (desktop: `search/live/collect.rs`); the tool that
//! shapes it for a model reads it (`cmdr-agent-tools`).

use std::time::Duration;

use super::state::{SearchRunCoverage, SearchRunError};
use crate::types::SearchResultEntry;

/// How long an agent's search waits for its answer when it names no budget.
///
/// Long enough for a cold arena on a big drive (10.9 s measured on a 13.5 M-entry
/// NAS index) plus a short walk, short enough to stay inside a typical MCP client's
/// request timeout. Past it the walk keeps going and the reply says so.
pub const AGENT_WAIT_DEFAULT: Duration = Duration::from_secs(20);

/// The longest an agent may ask to wait. A tool call is somebody's turn: past
/// this the honest answer is "here's what I have, ask again".
pub const AGENT_WAIT_MAX: Duration = Duration::from_secs(120);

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
    pub target_volume_id: String,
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
