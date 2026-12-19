//! The path-addressed reads: a question over explicit places, answered from what the host's
//! indexes and walks hold, never from a pane.

mod search;

pub(crate) use search::{SearchRefusal, SearchRequest};
pub use search::{row_limit, run_search, search, shape_ai_search, wait_budget};
