//! No Finder here: nothing to ask, so no answer.

/// No status: only macOS has a Finder to automate.
pub(crate) fn finder_status() -> Option<i32> {
    None
}
