//! The path-addressed reads: a question over explicit places, answered from what the host's
//! indexes and walks hold, never from a pane.
//!
//! - `about_item`: what one file or folder is, where it came from, what owns it, what removing
//!   it would mean.
//! - `search`: the live and indexed search over explicit places.

mod about;
mod search;

pub(crate) use about::AboutItemRequest;
pub use about::about_item;
pub(crate) use search::{SearchRefusal, SearchRequest};
pub use search::{row_limit, run_search, search, shape_ai_search, wait_budget};
