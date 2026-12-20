//! No Finder tags here: `tag_items` answers "unavailable".

use std::sync::Arc;

use cmdr_agent_tools::Tags;

pub(crate) fn tag_writer() -> Option<Arc<dyn Tags>> {
    None
}
