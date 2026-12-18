//! Which routes a macOS trash tries after `trashItemAtURL` refuses, in order, and
//! which one landed. Pure: the platform arm (`platform/macos/`) hands in the facts
//! and the attempts, so the decisions are testable without a File Provider.
//!
//! Why the routes exist at all (cmdr-reports#164): macOS's `fileproviderd` refuses
//! `trashItemAtURL` (513, no underlying error) for a cloud-drive item the calling
//! app didn't create, before the provider is even asked. Finder never calls that
//! API, and `FSMoveObjectToTrashSync` doesn't either. DETAILS § "A cloud drive
//! refuses the trash".

use super::super::super::super::types::TrashRefusalKind;
use super::super::FinderFallback;

/// One way to move an item to the Trash after `NSFileManager.trashItemAtURL`, the
/// documented API that's always tried first, refused it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum TrashRoute {
    /// `FSMoveObjectToTrashSync`: CarbonCore's deprecated in-process trash, which
    /// does a real trash (Put Back, name de-duplication) without asking
    /// `fileproviderd` for permission.
    CarbonCore,
    /// Asking Finder over Apple Events, only with the person's go.
    Finder,
}

impl TrashRoute {
    /// The route's name in a log line and an error-code chain.
    pub(crate) fn log_name(self) -> &'static str {
        match self {
            Self::CarbonCore => "FSMoveObjectToTrashSync",
            Self::Finder => "Finder",
        }
    }
}

/// What the first refusal and the item say, read right after `trashItemAtURL`
/// refused (it's atomic, so the item is still where it was).
#[derive(Debug, Clone, Copy)]
pub(crate) struct RefusalFacts {
    /// `trashItemAtURL`'s refusal, classified from its `NSError` code, before any
    /// narrowing by the item.
    pub first: TrashRefusalKind,
    /// Strictly inside a known cloud drive (`cloud_trash::is_inside_known_cloud_drive`).
    pub in_cloud_drive: bool,
    /// The item carries a lock flag. Every route refuses it, and Finder would raise
    /// its own "locked item" question, so no fallback runs.
    pub locked: bool,
    /// The item is a symlink. Finder resolves a path through its leaf link, so it
    /// would trash the TARGET; only the in-process routes act on the link itself.
    pub symlink: bool,
}

/// The routes to try after `trashItemAtURL` refused, in order. Empty for every
/// refusal outside a cloud drive: those keep today's typed refusal and its advice.
///
/// ❗ Only a permission-shaped refusal (513 and friends) or a missing trash (3328)
/// falls back: those are what `fileproviderd` answers. ❌ Never route on the folder
/// alone for any OTHER refusal: an unknown error deserves its own words, and a
/// second route can't fix it.
pub(crate) fn fallback_routes(facts: RefusalFacts, finder: FinderFallback) -> Vec<TrashRoute> {
    let provider_shaped = matches!(
        facts.first,
        TrashRefusalKind::NotPermitted | TrashRefusalKind::NoTrashForVolume
    );
    if !facts.in_cloud_drive || !provider_shaped || facts.locked {
        return Vec::new();
    }
    let mut routes = vec![TrashRoute::CarbonCore];
    if finder == FinderFallback::On && !facts.symlink {
        routes.push(TrashRoute::Finder);
    }
    routes
}

/// Tries each route in order until one lands, returning its result and the route,
/// or every route's refusal in order.
pub(crate) fn first_that_lands<T, E>(
    routes: &[TrashRoute],
    mut attempt: impl FnMut(TrashRoute) -> Result<T, E>,
) -> Result<(T, TrashRoute), Vec<(TrashRoute, E)>> {
    let mut refusals = Vec::new();
    for route in routes {
        match attempt(*route) {
            Ok(landed) => return Ok((landed, *route)),
            Err(refusal) => refusals.push((*route, refusal)),
        }
    }
    Err(refusals)
}

/// Whether a trash folder's write probe proves it unwritable: it EXISTS and
/// refuses us with `EACCES` or `EPERM`. ❗ A missing folder (`ENOENT`, errno 2) is
/// NOT unwritable: a File Provider names `<root>/.Trash`, which often doesn't
/// exist, and reading that as "your Trash takes no writes" sent people off to
/// repair a Trash that was fine (cmdr-reports#164).
pub(crate) fn trash_folder_refuses_writes(probe_errno: Option<i32>) -> bool {
    const EPERM: i32 = 1;
    const EACCES: i32 = 13;
    matches!(probe_errno, Some(EPERM | EACCES))
}

#[cfg(test)]
#[path = "routes_tests.rs"]
mod tests;
