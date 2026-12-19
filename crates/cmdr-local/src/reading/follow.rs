//! How a lister learns whether a child link points at a folder.
//!
//! A link's folderness is its target's, one `stat` away, and that `stat` is where a link into
//! `~/Library/Messages` raised a macOS privacy prompt over the Full Disk Access question (#2116).
//! A [`LinkFollow`] answers it:
//!
//! - **Question closed**: the plain `stat` every lister always did, inline.
//! - **Question open** ([`ListingHost::full_disk_access_pending`], asked once per listing): the
//!   link is resolved to the place it physically is (`cmdr_fs::physical_walk`, from the folder's
//!   canonical path, so a `..` after a symlinked ancestor lands where the OS lands), every
//!   component checked against `cmdr_fs::tcc_paths` BEFORE it's looked at. A refused target stays
//!   a link of unknown kind (`is_directory` false): nothing protected was touched, and opening it
//!   asks the target then (`entry-activation.ts`).
//!
//! Dead mounts are NOT handled here: a link onto one stalls its listing as it always did.
//! `crates/cmdr-local/DETAILS.md` § "Following a link" says why.

use std::collections::VecDeque;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use cmdr_fs::physical_walk::{Step, resolve_physical};
use cmdr_fs::tcc_paths::is_potentially_tcc_restricted;
use cmdr_fs::volume::host::listings::ListingHost;

/// Plain `stat` on every platform. Spelled here rather than through `platform::stat`: `platform`
/// reaches `row`, which holds a `LinkFollow`, so naming it closed a `bulk, follow, platform, row`
/// module cycle.
fn stat_is_dir(path: &Path) -> bool {
    std::fs::metadata(path).is_ok_and(|m| m.is_dir())
}

/// A listing's way of following links.
pub(crate) struct LinkFollow {
    /// The Full Disk Access question was on screen when the listing started.
    fda_pending: bool,
    /// The last folder's canonical path, so one listing canonicalizes its folder once.
    parent: Mutex<Option<(PathBuf, Option<PathBuf>)>>,
}

impl LinkFollow {
    /// The follower for one listing, asking `listings` ONCE whether the question is on screen.
    pub(crate) fn of(listings: &dyn ListingHost) -> Self {
        Self::new(listings.full_disk_access_pending())
    }

    /// A follower with no gate, for a test with no host to ask.
    #[cfg(test)]
    pub(crate) fn ungated() -> Self {
        Self::new(false)
    }

    fn new(fda_pending: bool) -> Self {
        Self {
            fda_pending,
            parent: Mutex::new(None),
        }
    }

    /// Whether the link at `link` points at a folder. `false` for a link to a file, a broken
    /// link, and (question open) a link that reaches a protected place.
    pub(crate) fn target_is_dir(&self, link: &Path) -> bool {
        if !self.fda_pending {
            return stat_is_dir(link);
        }
        self.gated_is_dir(link, &is_potentially_tcc_restricted, &stat_is_dir)
    }

    /// The gated follow with the rule and the `stat` injected, so a test names its own protected
    /// place and counts the follows.
    fn gated_is_dir(&self, link: &Path, restricted: &dyn Fn(&Path) -> bool, is_dir: &dyn Fn(&Path) -> bool) -> bool {
        let (Some(folder), Some(name)) = (link.parent(), link.file_name()) else {
            return false;
        };
        // The link's own folder is the listing's, so it's taken as read (and canonicalized, so
        // `..` pops physical ancestors).
        let start = {
            let mut cache = self.parent.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            match &*cache {
                Some((cached, canonical)) if cached == folder => canonical.clone(),
                _ => {
                    let canonical = std::fs::canonicalize(folder).ok();
                    *cache = Some((folder.to_path_buf(), canonical.clone()));
                    canonical
                }
            }
        };
        let Some(start) = start else { return false };
        let steps = VecDeque::from([Step::Name(name.to_os_string())]);
        let check = &mut |place: &Path| if restricted(place) { Err(()) } else { Ok(()) };
        resolve_physical(start, steps, check).is_ok_and(|target| is_dir(&target))
    }
}

#[cfg(test)]
#[path = "follow_test.rs"]
mod follow_test;
