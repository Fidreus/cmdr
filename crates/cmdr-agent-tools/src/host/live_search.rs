//! The live search a host runs for the `search` tool: the host's index, its walk, and its
//! calendar. The crate hands it a typed query and gets back the folded answer; routing the query
//! to its one volume, loading the arena, and walking what the index can't answer for are the
//! host's.

use std::sync::Arc;
use std::time::Duration;

use cmdr_search::SearchQuery;
use cmdr_search::run::LiveAnswer;
use cmdr_search::translate::LocalDays;

/// Why a search couldn't start. Typed, so the tool branches on the variant, never on the words.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LiveSearchError {
    /// The query's scope names paths on more than one volume (`volume_ids`, first-seen order); a
    /// search covers one drive at a time.
    ScopeSpansVolumes {
        /// Every volume the scope's paths live on.
        volume_ids: Vec<String>,
    },
    /// The run's thread wouldn't spawn. The message is the whole sentence.
    CouldntStart(String),
}

/// The host's live search, a fact source: it reports what a run found and the calendar and home
/// folder this machine's dates and `~` mean.
pub trait LiveSearch: Send + Sync {
    /// Run `query` and wait up to `budget` for its answer. `on_index` is the index a placement
    /// already chose (`None` routes by the query's scope). Blocking: call it on the runtime's
    /// blocking pool. Returning doesn't stop the walk: its rows land in the index either way, so
    /// the same search run again continues from where this one left off.
    fn run(&self, query: SearchQuery, on_index: Option<&str>, budget: Duration) -> Result<LiveAnswer, LiveSearchError>;

    /// This machine's calendar: what a date argument and a spoken date mean to the person.
    fn calendar(&self) -> Arc<dyn LocalDays + Send + Sync>;

    /// This machine's home folder, as an app path: what `~` in a scope means.
    fn home_dir(&self) -> Option<String>;
}
