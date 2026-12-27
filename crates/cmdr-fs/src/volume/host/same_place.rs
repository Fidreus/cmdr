//! Whether a place that went away and came back is still the one it was.
//!
//! A server can answer under the same address and name with something else behind it: a NAS that
//! serves an empty folder until its disks are up, or another box that took over the name. A
//! backend sees what's there, before and after; what counts as proof is the host's, which weighs
//! the same thing when it opens a share again itself.

use std::collections::HashMap;
use std::fmt;
use std::sync::Arc;

use serde::{Deserialize, Serialize};

/// What a place's top folder looked like. ❗ `Debug` names nothing: the names are the person's.
///
/// An editing session keeps one on disk, so a new field needs `#[serde(default)]`.
// DEFAULT-OK: a look that found nothing proves nothing, so an operation waits.
#[derive(Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PlaceLook {
    /// The GUID the server named itself with, `8-4-4-4-12` hex digits; all zeros when it has none.
    pub server_guid: String,
    /// The folder's own number on its file system.
    pub own: Option<u64>,
    /// The number behind each name in it, or the first of them in a long folder.
    pub entries: HashMap<String, u64>,
    /// The connection it was taken over, for as long as Cmdr runs. `None` where nobody said.
    #[serde(skip)]
    pub over: Option<OneConnection>,
}

impl fmt::Debug for PlaceLook {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "PlaceLook({} names)", self.entries.len())
    }
}

/// One unbroken connection to a place, equal only to itself: what's behind it can't have become
/// another place, whatever people did to the names there.
#[derive(Clone)]
pub struct OneConnection(Arc<()>);

impl OneConnection {
    /// A connection that was just made.
    #[expect(
        clippy::new_without_default,
        reason = "each one is another, so there's no default one"
    )]
    pub fn new() -> Self {
        Self(Arc::new(()))
    }
}

impl PartialEq for OneConnection {
    fn eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }
}

impl Eq for OneConnection {}

/// Where a volume leads now, for somebody who knew it earlier (`Volume::place_now`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PlaceNow {
    /// This place can't be told from others, so there's nothing to hold it to.
    NotTold,
    /// The place it was, or the first look at it. What to know it by from now on.
    Same(PlaceLook),
    /// Another place, or one nobody can prove to be the same. With what it looks like, for a person who
    /// says that it's the one all the same; `None` when its folder won't list.
    Another(Option<PlaceLook>),
}

/// Judges two looks at one place.
///
/// ❗ An operation carries on into the place on a yes, and a move deletes originals on its word:
/// what can't be told is a no.
pub trait SamePlace: Send + Sync {
    /// Whether `now` is provably the place `was` was.
    fn is_the_same(&self, was: &PlaceLook, now: &PlaceLook) -> bool;
}

/// Nobody to judge, so nothing is ever proven.
pub(super) struct NothingProven;

impl SamePlace for NothingProven {
    fn is_the_same(&self, _was: &PlaceLook, _now: &PlaceLook) -> bool {
        false
    }
}
