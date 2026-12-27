//! The app's one [`Drives`], and the one of each part that follows the open listings: the change
//! watches, the git browser, and the restic browser.
//!
//! These are the handles everyone calls. Who answers their questions, and the launch steps that
//! build them, is `host_wiring/drives.rs`, which knows the rest of the app so this module doesn't.

use std::sync::OnceLock;

use crate::file_system::git::wiring::GitBrowser;
use crate::file_system::restic::wiring::ResticBrowser;
use crate::file_system::watcher::ListingWatches;
use crate::volume_lifecycle::drives::Drives;

/// The parts that follow the open listings. They ask the app per call, so they're there before the
/// listing engine that's built over them.
pub(crate) struct ListingParts {
    pub watches: ListingWatches,
    pub git: GitBrowser,
    pub restic: ResticBrowser,
}

static DRIVES: OnceLock<Drives> = OnceLock::new();
static LISTING_PARTS: OnceLock<ListingParts> = OnceLock::new();

/// Keeps what `host_wiring::drives::install` built, the only caller.
pub(crate) fn install(drives: Drives) {
    if DRIVES.set(drives).is_err() {
        log::warn!(target: "volume", "the drives were already wired; keeping the first answers");
    }
}

/// Keeps what `host_wiring::drives::install_listing_parts` built, the only caller.
pub(crate) fn install_listing_parts(parts: ListingParts) {
    if LISTING_PARTS.set(parts).is_err() {
        log::warn!(target: "volume", "the listing parts were already wired; keeping the first ones");
    }
}

/// The drives: eject, the gate every index stop and start goes through, and the mount watchers. In
/// a test binary, where nothing installs, over the app's real answers minus the window. In the app a
/// read before [`install`] is a bug, and it ends the app: a second gate would let an index start on
/// a drive that's leaving.
pub(crate) fn drives() -> &'static Drives {
    DRIVES.get_or_init(uninstalled)
}

/// The change watches on the open listings.
pub(crate) fn watches() -> &'static ListingWatches {
    &listing_parts().watches
}

/// The git browser: its portal, and the switch that turns it on.
pub(crate) fn git() -> &'static GitBrowser {
    &listing_parts().git
}

/// The restic browser: its hub, and the repos open panes keep watched.
pub(crate) fn restic() -> &'static ResticBrowser {
    &listing_parts().restic
}

fn listing_parts() -> &'static ListingParts {
    LISTING_PARTS.get_or_init(parts_uninstalled)
}

#[cfg(test)]
fn uninstalled() -> Drives {
    crate::host_wiring::drives::without_an_app()
}

#[cfg(not(test))]
fn uninstalled() -> Drives {
    panic!("the drives were used before `lib.rs` wired them")
}

#[cfg(test)]
fn parts_uninstalled() -> ListingParts {
    crate::host_wiring::drives::listing_parts()
}

#[cfg(not(test))]
fn parts_uninstalled() -> ListingParts {
    panic!("the listing watches were used before `lib.rs` wired them")
}

#[cfg(test)]
mod tests {
    use crate::test_support::place_in_lib_rs;

    /// A read before the wiring ends the app, so both come ahead of everything that opens a
    /// listing, starts an index, registers a volume, or watches the mounts.
    #[test]
    fn the_app_wires_the_drives_before_anything_can_use_them() {
        assert!(
            place_in_lib_rs("host_wiring::drives::install_listing_parts(")
                < place_in_lib_rs("host_wiring::volume_routes::install(")
        );
        let wired = place_in_lib_rs("host_wiring::drives::install(");
        assert!(place_in_lib_rs("host_wiring::network::install(") < wired);
        for user in [
            "host_wiring::tools::connect(",
            "host_wiring::operations::install(",
            "host_wiring::index::install(",
            "file_system::startup::register_volumes(",
            "platform_startup::install(",
        ] {
            assert!(
                wired < place_in_lib_rs(user),
                "`{user}` comes before the drives are wired"
            );
        }
    }
}
