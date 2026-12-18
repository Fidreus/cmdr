//! Which routes a macOS trash tries after `trashItemAtURL` refuses, in order, and
//! which one landed. Pure: the platform arm (`platform/macos/`) hands in the facts
//! and the attempts, so the decisions are testable without a File Provider.
//!
//! Why the routes exist at all (cmdr-reports#164, #165, #166): macOS's
//! `fileproviderd` refuses `trashItemAtURL` (513, no underlying error) for a
//! cloud-drive item the calling app didn't create, before the provider is even
//! asked, on OneDrive and iCloud Drive alike. Finder never calls that API, and
//! `FSMoveObjectToTrashSync` doesn't either. DETAILS § "A cloud drive refuses the
//! trash".

use std::ffi::{OsStr, OsString};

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
    /// A no-replace rename into the trash folder macOS names for the item, ONLY for
    /// a drive whose trash folder syncs ([`DriveTrash::Synced`], iCloud Drive's
    /// `~/Library/Mobile Documents/.Trash`). It's where Finder and `trashItemAtURL`
    /// put an iCloud item: it stays in iCloud's Recently Deleted, nothing downloads,
    /// and it shows in the Trash.
    ProviderTrash,
    /// Asking Finder over Apple Events, only with the person's go.
    Finder,
}

impl TrashRoute {
    /// The route's name in a log line and an error-code chain.
    pub(crate) fn log_name(self) -> &'static str {
        match self {
            Self::CarbonCore => "FSMoveObjectToTrashSync",
            Self::ProviderTrash => "provider trash",
            Self::Finder => "Finder",
        }
    }
}

/// Which trash a cloud drive's items can reach besides the Mac's own.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum DriveTrash {
    /// Only the Mac's `~/.Trash`. A third-party File Provider's own `<root>/.Trash`
    /// is unsynced: an item moved there vanishes locally, a delete in disguise
    /// (verified with OneDrive, cmdr-reports#164 "Non-Finder routes").
    MacTrash,
    /// The drive also keeps a synced trash folder that macOS names for its items
    /// (`cmdr_fs::cloud_provider::CloudProvider::keeps_a_synced_trash`, iCloud Drive).
    Synced,
}

/// What the first refusal and the item say, read right after `trashItemAtURL`
/// refused (it's atomic, so the item is still where it was).
#[derive(Debug, Clone, Copy)]
pub(crate) struct RefusalFacts {
    /// `trashItemAtURL`'s refusal, classified from its `NSError` code, before any
    /// narrowing by the item.
    pub first: TrashRefusalKind,
    /// Strictly inside a known cloud drive (`cloud_trash/platform/macos.rs::cloud_drive_holding`), and
    /// which trash it keeps; `None` outside every one.
    pub drive: Option<DriveTrash>,
    /// The item's own `SF_DATALESS` (`cloud_trash::is_online_only`): its bytes live
    /// only in the cloud, so a route that leaves the drive downloads them first.
    pub online_only: bool,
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
///
/// ❗ A drive with a synced trash (iCloud) tries that trash FIRST: it's exactly where
/// `trashItemAtURL` puts an item it allows, and the item stays in the provider's
/// Recently Deleted on every device. CarbonCore's `~/.Trash` takes it out of the
/// drive, which the provider records as a delete. ❗ An online-only file never goes
/// through CarbonCore there: it downloads the file first, inside one blocking call
/// with no progress and no cancel. (A third-party drive's online-only file doesn't get here:
/// F8 routes it to the permanent delete up front, `cloud_trash.rs`.)
pub(crate) fn fallback_routes(facts: RefusalFacts, finder: FinderFallback) -> Vec<TrashRoute> {
    let provider_shaped = matches!(
        facts.first,
        TrashRefusalKind::NotPermitted | TrashRefusalKind::NoTrashForVolume
    );
    let Some(drive) = facts.drive else {
        return Vec::new();
    };
    if !provider_shaped || facts.locked {
        return Vec::new();
    }
    let mut routes = match (drive, facts.online_only) {
        (DriveTrash::MacTrash, _) => vec![TrashRoute::CarbonCore],
        (DriveTrash::Synced, false) => vec![TrashRoute::ProviderTrash, TrashRoute::CarbonCore],
        (DriveTrash::Synced, true) => vec![TrashRoute::ProviderTrash],
    };
    if finder == FinderFallback::On && !facts.symlink {
        routes.push(TrashRoute::Finder);
    }
    routes
}

/// The name an item takes in a provider's trash on the `attempt`th try (from 1):
/// its own, then `name 2.ext`, `name 3.ext`, so a same-named item already there is
/// never replaced. The number goes before the LAST extension; a dotfile or a name
/// without one gets it at the end.
pub(crate) fn provider_trash_name(original: &OsStr, attempt: u32) -> OsString {
    if attempt <= 1 {
        return original.to_os_string();
    }
    let path = std::path::Path::new(original);
    let mut name = path.file_stem().unwrap_or(original).to_os_string();
    name.push(format!(" {attempt}"));
    if let Some(extension) = path.extension() {
        name.push(".");
        name.push(extension);
    }
    name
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
