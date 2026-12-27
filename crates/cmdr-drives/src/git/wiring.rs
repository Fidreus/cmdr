//! The git browser: the parked [`GitPortal`], the switch that turns it on, and the listing
//! refreshes a repo's change drives.
//!
//! Everything here is a decision made ABOUT git, so none of it belongs beside the code that talks
//! to a repository. The watcher knows that a repository's state moved and what it says now; whoever
//! hears that (the sink [`GitBrowser::install_portal`] is handed) tells the breadcrumb chip and has
//! every open pane standing in a virtual `.git` tree re-read
//! ([`GitBrowser::refresh_virtual_listings`]).

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, OnceLock};

use cmdr_fs::app_path::{AppPath, AppPathBuf, PathArithmetic};
use cmdr_fs::volume::{DirectoryChange, VolumeId};
use cmdr_git::{GitPortal, GitStateSink, no_git_state_sink};
use cmdr_listing::ListingId;

use crate::listing_side::ListingSide;

/// The one git browser of an app. Cheap to clone; every clone is the same browser.
#[derive(Clone)]
pub struct GitBrowser(pub(super) Arc<Inner>);

pub(super) struct Inner {
    pub(super) side: Arc<dyn ListingSide>,
    portal: OnceLock<Arc<GitPortal>>,
    /// Whether the virtual `.git` portal is enabled. Set from the
    /// `fileExplorer.git.showVirtualGitPortal` setting at startup and on every toggle.
    ///
    /// THE one switch: the route (`crates/cmdr-volumes/src/registry/git_routing.rs`) consults it
    /// before routing and [`GitPortalOverlay`](super::overlay::GitPortalOverlay) before
    /// contributing, so `false` means a `.git` tree is whatever is on disk.
    enabled: AtomicBool,
    /// The repository each open listing holds a subscriber on (`arming.rs`).
    ///
    /// Keyed by listing id rather than derived from the path again at close time, so
    /// a release gives back exactly what its own open took: the portal toggle, or
    /// the repository itself, may have moved in between.
    pub(super) armed: Mutex<HashMap<ListingId, PathBuf>>,
}

/// Builds a portal over the app's real volume host, reporting repo changes into `sink`.
#[cfg(not(any(test, feature = "testing")))]
fn build_portal(side: &dyn ListingSide, sink: Arc<dyn GitStateSink>) -> Arc<GitPortal> {
    Arc::new(GitPortal::new(side.host(), sink))
}

/// The same portal in a test binary, with a SCRIPTED watcher: `fire_watcher`
/// stands in for the operating system.
///
/// Every cell that reaches [`GitBrowser::portal`] gets this one, which is what makes an
/// arming assertion cost a repository open rather than a real FSEvents stream
/// on the gitdir. A cell that wants the real thing builds its own
/// portal with `GitPortal::new`, and exactly one does (`wiring_tests`, for the
/// debounce).
#[cfg(any(test, feature = "testing"))]
fn build_portal(side: &dyn ListingSide, sink: Arc<dyn GitStateSink>) -> Arc<GitPortal> {
    Arc::new(GitPortal::with_scripted_watcher(side.host(), sink))
}

impl GitBrowser {
    /// A browser with the portal switched on, over what `side` answers.
    pub fn new(side: Arc<dyn ListingSide>) -> Self {
        Self(Arc::new(Inner {
            side,
            portal: OnceLock::new(),
            enabled: AtomicBool::new(true),
            armed: Mutex::default(),
        }))
    }

    /// Parks the portal, reporting repo changes into `sink`.
    ///
    /// Call once at startup, before a pane can browse a `.git`: the route, the
    /// listing overlay, and every IPC command reach the portal through [`Self::portal`].
    /// A second call keeps the first portal and is ignored, so a test fixture and
    /// the app wiring can both call it without fighting.
    pub fn install_portal(&self, sink: Arc<dyn GitStateSink>) {
        if self.0.portal.set(build_portal(&*self.0.side, sink)).is_err() {
            log::debug!(target: "git", "the git portal was already installed; keeping the first one");
        }
    }

    /// The git portal.
    ///
    /// ❗ This is where the one built for the app is parked, ❌ not how a volume finds a
    /// portal: a `GitPortalVolume` carries the portal it was built over, and a test
    /// builds its own. Falls back to a detached-sink portal (real host, nowhere to
    /// report) so a test binary that never runs `setup()` still browses a repo.
    pub fn portal(&self) -> &Arc<GitPortal> {
        self.0
            .portal
            .get_or_init(|| build_portal(&*self.0.side, no_git_state_sink()))
    }

    /// Sets the virtual portal preference. Called from app setup after loading
    /// settings, and live from the `set_show_virtual_git_portal` command on each
    /// toggle.
    pub fn set_virtual_portal_enabled(&self, enabled: bool) {
        self.0.enabled.store(enabled, Ordering::Relaxed);
    }

    /// Returns whether the virtual `.git` portal is enabled.
    pub fn is_virtual_portal_enabled(&self) -> bool {
        self.0.enabled.load(Ordering::Relaxed)
    }
}

impl GitBrowser {
    /// Whether the portal, as switched on right now, serves `path`: it reaches into
    /// one of a repo's six virtual `.git` trees AND the toggle is on.
    ///
    /// Pure string work over path segments plus one atomic read, so it's free on a
    /// hot path. With the portal off it answers `false` for every path, which is the
    /// point: `.git/branches/` is then whatever is on disk, and a write to it is an
    /// ordinary local write.
    ///
    /// The seams that route by it read [`ResolvedVolume::routed`](cmdr_fs::volume::ResolvedVolume)
    /// instead; this is for the guards that have only a path.
    pub fn portal_serves(&self, path: &AppPath) -> bool {
        self.is_virtual_portal_enabled() && cmdr_git::portal_route(path).is_some()
    }
}

impl GitBrowser {
    /// Re-reads every open listing a repo change can have moved, so a pane standing
    /// in one picks up a ref change.
    pub fn refresh_virtual_listings(&self, repo_root: &Path) {
        for (volume_id, listing_path) in self.listings_a_repo_change_re_reads(repo_root) {
            self.0
                .side
                .directory_changed(&volume_id, &listing_path, DirectoryChange::FullRefresh);
        }
    }
}

impl GitBrowser {
    /// The `(volume_id, path)` pairs a change to the repo at `repo_root` re-reads:
    /// every open listing at or under one of the six virtual
    /// `.git/{branches,tags,commits,stash,worktrees,submodules}/…` trees, plus the
    /// repo's `.git/` itself.
    ///
    /// ❗ `.git/` is in the set because its six category rows carry live counts
    /// ("12 branches"), which the overlay reads off the repository each time the
    /// listing is built. `.git/`'s own FSEvents watch is non-recursive, so creating
    /// `refs/heads/feature` never touches it and those counts would sit at whatever
    /// they were when the pane opened.
    ///
    /// ❗ Only `.git/` itself and the six trees, ❌ never everything under `.git/`:
    /// re-reading `objects/`, `hooks/`, and `logs/` panes on every commit is work no
    /// ref change can have made necessary.
    ///
    /// ❗ Every volume, not only the boot one. A repo lives just as happily on an
    /// external disk or an OS-mounted share, and those get their own volume ids;
    /// filtering to the default volume left an open portal pane on one showing stale
    /// children after a `git checkout`. These are absolute host paths under a real
    /// `.git`, which a protocol-only volume's paths can never match.
    ///
    /// Split out from the refresh so the choice can be asserted on without
    /// driving a re-read.
    pub(crate) fn listings_a_repo_change_re_reads(&self, repo_root: &Path) -> Vec<(VolumeId, AppPathBuf)> {
        self.listings_matching(|listing_path| {
            // A worktree root crosses to the OS to meet the watcher's canonical one.
            repo_a_listing_shows(listing_path)
                .and_then(|worktree_root| worktree_root.to_native().ok())
                .is_some_and(|worktree_root| canonical(&worktree_root) == repo_root)
        })
    }
}

/// The worktree root of a listing standing in a repo's virtual `.git`: a path
/// inside one of the six trees, or the `.git/` landing listing itself. Nothing
/// for every other path, `.git/objects/` and `.git/hooks/` included.
///
/// ❗ Lexical, ❌ no `stat`: a caller on a hot path can ask this and only then pay
/// for the filesystem.
pub(crate) fn repo_a_listing_shows(listing_path: &AppPath) -> Option<AppPathBuf> {
    if let Some(worktree_root) = cmdr_git::portal_route(listing_path) {
        return Some(worktree_root);
    }
    if listing_path.file_name()? != ".git" {
        return None;
    }
    listing_path.parent().map(AppPath::to_owned)
}

/// `path` with every symlink resolved, or `path` itself when it can't be.
///
/// ❗ A repo change is matched to a listing by CANONICAL worktree root, ❌ never
/// by comparing the paths as strings. A listing keeps whatever spelling the user
/// navigated with, while a watcher report carries the canonical root, so on macOS
/// a repo under `/tmp` (a symlink to `/private/tmp`) matched no listing at all and
/// the pane never re-read (caught by `git-portal.spec.ts`, 2026-09-05). One
/// `realpath` per candidate, and only for listings that name a `.git`.
fn canonical(path: &Path) -> PathBuf {
    std::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf())
}

impl GitBrowser {
    /// Every open listing whose path `wanted` accepts, as `(volume_id, path)`.
    ///
    /// The one walk of the listing cache both selections go through, so "which
    /// listings does this change reach?" is answered by a predicate rather than by a
    /// second copy of the iteration.
    fn listings_matching(&self, wanted: impl Fn(&AppPath) -> bool) -> Vec<(VolumeId, AppPathBuf)> {
        let listings = self.0.side.listings();
        let mut out = Vec::new();
        for entry in listings.summaries() {
            let Some((_, listing_path)) = listings.location(&entry.listing_id) else {
                continue;
            };
            if !wanted(&listing_path) {
                continue;
            }
            if !listings
                .listings_for_path_on_volume(&entry.volume_id, &listing_path)
                .is_empty()
            {
                out.push((entry.volume_id, listing_path));
            }
        }
        out
    }
}

impl GitBrowser {
    /// Refreshes every open listing the portal toggle can change: a repo's `.git/`
    /// itself (whose rows gain or lose the six categories) and anything under it.
    /// Called when the user flips the setting, so panes already showing one pick the
    /// change up without a manual reload.
    ///
    /// **Asks the LISTING CACHE which listings those are, ❌ never the watcher
    /// registry.** A pane standing in `.git/` doesn't imply a `subscribe_git_state`
    /// for that repo, so deriving the set from subscribed repos left the pane the
    /// user was looking at showing six rows the portal no longer serves (caught by
    /// `git-portal.spec.ts`, 2026-09-05).
    ///
    /// Over-selecting here is a re-read and nothing more, which is why a path-shape
    /// check is the right instrument: ❗ it decides what to RE-READ, not what a
    /// mutation may touch. That distinction is exactly what the deleted
    /// `local_posix` guards got wrong.
    pub fn refresh_all_virtual_listings_after_toggle(&self) {
        for (volume_id, path) in self.listings_inside_a_dot_git() {
            self.0
                .side
                .directory_changed(&volume_id, &path, DirectoryChange::FullRefresh);
        }
    }
}

/// Whether `path` IS a `.git` directory or sits inside one.
fn is_inside_a_dot_git(path: &AppPath) -> bool {
    path.names().any(|name| name == ".git")
}

impl GitBrowser {
    /// Every cached listing whose path IS a `.git` directory or sits inside one.
    pub(crate) fn listings_inside_a_dot_git(&self) -> Vec<(VolumeId, AppPathBuf)> {
        let listings = self.0.side.listings();
        listings
            .summaries()
            .into_iter()
            .filter_map(|entry| {
                listings
                    .location(&entry.listing_id)
                    .map(|(_, path)| (entry.volume_id, path))
            })
            .filter(|(_, path)| is_inside_a_dot_git(path))
            .collect()
    }
}
