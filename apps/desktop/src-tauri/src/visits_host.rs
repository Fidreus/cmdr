//! The app's one [`VisitStore`]: which folders the person opened in Cmdr.
//!
//! This is what everyone calls. The launch step that builds it, and what hands its counts
//! to the scorer, is `host_wiring/visits.rs`.

use std::sync::{Arc, OnceLock};
use std::time::Duration;

use cmdr_visits::VisitStore;

/// How long quitting waits for visits to reach the disk: a save takes milliseconds, and a
/// disk that doesn't answer must not keep Cmdr from quitting.
const EXIT_SAVE_CAP: Duration = Duration::from_secs(2);

static VISITS: OnceLock<Arc<VisitStore>> = OnceLock::new();

/// Keeps the store `host_wiring::visits::install` built, the only caller.
pub(crate) fn install(built: Arc<VisitStore>) {
    if VISITS.set(built).is_err() {
        log::warn!(target: "visits", "the visit store was already installed; keeping the first one");
    }
}

/// This app's visit store, or `None` when no data dir resolved at launch (and in a test
/// binary, which never installs one).
pub(crate) fn visits() -> Option<&'static Arc<VisitStore>> {
    VISITS.get()
}

/// Quit: writes what's waiting and lets a save under way finish, briefly.
pub(crate) fn save_on_exit() {
    if let Some(visits) = visits()
        && !visits.save_before_quitting(EXIT_SAVE_CAP)
    {
        log::warn!(target: "visits", "Quit before the last visits reached the disk");
    }
}
