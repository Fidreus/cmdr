//! Which repos the open snapshots listings keep watched: the state behind `snapshot_watch.rs`.

use std::collections::HashMap;
use std::path::PathBuf;

use cmdr_fs::app_path::{AppName, AppPathBuf, PathArithmetic};
use cmdr_fs::volume::VolumeId;
use cmdr_listing::ListingId;
use notify_debouncer_full::notify::RecommendedWatcher;
use notify_debouncer_full::{Debouncer, NoCache};

/// A repo, as the hub keys it: the parent's volume id and the repo folder, as
/// spelled.
#[derive(Clone, PartialEq, Eq, Hash, Debug)]
pub(super) struct RepoKey {
    pub(super) volume_id: VolumeId,
    /// The repo folder's app path, as the listings key it.
    pub(super) repo_root: AppPathBuf,
}

impl RepoKey {
    /// The repo's `snapshots/`, by the app path's own join.
    pub(super) fn snapshots_dir(&self) -> Option<AppPathBuf> {
        let name = AppName::from_app_spelling("snapshots").ok()?;
        self.repo_root.join(name).ok()
    }

    /// [`Self::snapshots_dir`] as the OS path `notify` watches: the one way down. A repo
    /// on a parent with no native path (a scheme path) has none to watch.
    pub(super) fn native_snapshots_dir(&self) -> Option<PathBuf> {
        self.snapshots_dir()?.native_if_any()
    }
}

/// One watched repo.
pub(super) struct Watch {
    /// Root listings holding it. The watch goes with the last.
    pub(super) holders: usize,
    /// Tells this watch apart from a later one on the same repo, so a stream
    /// armed for one that has since gone isn't kept by its successor.
    pub(super) epoch: u64,
    /// Our OS stream, when the parent is one `notify` can watch.
    pub(super) stream: Option<Stream>,
    /// A re-list is running; a change during it runs one more after.
    pub(super) refreshing: bool,
    pub(super) again: bool,
    /// Changes this watch acted on, and re-lists it ran: what the cells count.
    #[cfg(test)]
    pub(super) heard: usize,
    #[cfg(test)]
    pub(super) relists: usize,
}

/// What keeps a watch delivering: the OS stream, which disarms when dropped.
pub(super) enum Stream {
    #[cfg_attr(
        any(test, feature = "testing"),
        allow(dead_code, reason = "a test build arms a scripted stream")
    )]
    Notify(
        #[allow(dead_code, reason = "held only to keep the debouncer (and its OS watch) alive")]
        Box<Debouncer<RecommendedWatcher, NoCache>>,
    ),
    /// A test build's stream: no `fseventsd`, and a cell fires it by hand
    /// (`ResticBrowser::fire`). Same split as the listing watcher's.
    #[cfg(any(test, feature = "testing"))]
    Scripted,
}

/// Every open root listing's hold, and the watches they keep.
// DEFAULT-OK: empty is the truthful start: no pane shows a snapshots root yet.
#[derive(Default)]
pub(super) struct State {
    /// The repo each open root listing holds, keyed by listing id so a close
    /// gives back exactly what its open took.
    pub(super) holds: HashMap<ListingId, RepoKey>,
    pub(super) watches: HashMap<RepoKey, Watch>,
    pub(super) next_epoch: u64,
}
