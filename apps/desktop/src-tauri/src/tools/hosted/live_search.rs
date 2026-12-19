//! The app's answer to the agent tools' `LiveSearch` seam: the search host's one live run
//! (`search::run_live_collected`: the index half, then the walk, folded into one answer), this
//! machine's calendar, and its home folder.

use std::sync::Arc;
use std::time::Duration;

use cmdr_agent_tools::{LiveSearch, LiveSearchError};
use cmdr_search::SearchQuery;
use cmdr_search::run::LiveAnswer;
use cmdr_search::translate::LocalDays;

use crate::search::{self, CollectedSearchError, ScopeError};

/// The app's live search.
pub(super) struct AppLiveSearch;

impl LiveSearch for AppLiveSearch {
    fn run(&self, query: SearchQuery, on_index: Option<&str>, budget: Duration) -> Result<LiveAnswer, LiveSearchError> {
        search::run_live_collected(query, on_index, budget).map_err(|error| match error {
            CollectedSearchError::ScopeSpansVolumes(ScopeError::SpansMultipleVolumes { volume_ids }) => {
                LiveSearchError::ScopeSpansVolumes { volume_ids }
            }
            CollectedSearchError::CouldntStart(message) => LiveSearchError::CouldntStart(message),
        })
    }

    fn calendar(&self) -> Arc<dyn LocalDays + Send + Sync> {
        Arc::new(search::zone::SystemZone)
    }

    fn home_dir(&self) -> Option<String> {
        search::host_home_dir()
    }
}
