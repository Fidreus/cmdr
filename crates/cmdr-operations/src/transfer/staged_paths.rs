//! The scratch paths a staged write mints on its volume: [`Temp`] (the
//! `.cmdr-tmp-*` it writes) and an aside's name ([`aside_sibling`]). A leaf:
//! `staged_write` and `recovered_name` both name them, and `recovered_name`
//! naming `staged_write` would weld it to `volume::*` in a module cycle
//! (`scripts/check/checks/DETAILS.md` § "Rust module cycles").
//!
//! The app path is the value end to end: every volume call, ledger, and log reads
//! it, and a scratch sibling is minted beside it by the app path's own split and
//! join ([`scratch_sibling`]), so a POSIX server's `a\b` stays ONE name on Windows
//! too, and a name that isn't UTF-8 keeps its exact bytes in its temp's name.

use cmdr_fs::app_path::{AppName, AppPath, AppPathBuf, PathArithmetic};
use cmdr_fs::staging::{StagingClaim, StagingOwner, aside_sibling_name_with_uuid, temp_sibling_name_with_uuid};
use cmdr_fs::volume::Volume;

use super::super::host::{AnnouncedOnVolume, EngineHost};

/// A staged write's `.cmdr-tmp-*`: its claim (which keeps it out of the pane while
/// it lives) and its path on the destination volume.
pub(super) struct Temp {
    _claim: StagingClaim,
    app: AppPathBuf,
}

impl Temp {
    /// The `.cmdr-tmp-*` sibling of `final_path`, carrying `uuid`, minted and
    /// registered as in flight for `owner`.
    pub(super) fn mint(final_path: &AppPath, uuid: uuid::Uuid, owner: StagingOwner) -> Self {
        let (app, name) = scratch_sibling(final_path, |name| temp_sibling_name_with_uuid(name, uuid));
        Self {
            _claim: StagingClaim::new(name, owner),
            app,
        }
    }

    /// A temp already at `app` (a cell landing one it made), claimed as in flight under its
    /// last name.
    #[cfg(test)]
    pub(super) fn claiming(app: AppPathBuf, owner: StagingOwner) -> Self {
        let name = app.file_name().map(|name| name.wire().into_owned()).unwrap_or_default();
        Self {
            _claim: StagingClaim::new(name, owner),
            app,
        }
    }

    /// The temp as its volume addresses it, and as the ledgers and the logs name it.
    pub(super) fn app(&self) -> &AppPath {
        &self.app
    }
}

/// A displaced destination's aside (`volume/displaced_destination.rs`): the
/// `.cmdr-temp-*` sibling of `original` and its last name, minted as [`Temp::mint`]
/// mints a temp.
pub(super) fn aside_sibling(original: &AppPath, uuid: uuid::Uuid) -> (AppPathBuf, String) {
    scratch_sibling(original, |name| aside_sibling_name_with_uuid(name, uuid))
}

/// The scratch sibling `scratch_name` names beside `final_path`, and its last name.
///
/// Split and joined typed at `final_path`'s canonical twin, so its folder and last
/// name are the app path's: on macOS and Linux exactly `Path`'s, and on Windows a
/// POSIX server's `a\b` stays one name, where `Path` split it into a folder `a`. A
/// path with no typed split (a root, a spelling with no canonical twin) takes the
/// scratch suffix on its own text, a sibling all the same.
fn scratch_sibling(final_path: &AppPath, scratch_name: impl Fn(&str) -> String) -> (AppPathBuf, String) {
    if let Some(typed) = typed_scratch(final_path, &scratch_name) {
        return typed;
    }
    let text = final_path.wire();
    let text = text.trim_end_matches('/');
    let (folder, name) = text.rsplit_once('/').unwrap_or(("", text));
    let scratch = scratch_name(name);
    let app = AppPath::from_listed_row(&format!("{folder}/{scratch}"))
        .expect("a scratch name holds no `..` and the folder text came from an app path, which holds none")
        .into_owned();
    (app, scratch)
}

/// [`scratch_sibling`]'s typed split and join, `None` for a path it doesn't take.
fn typed_scratch(final_path: &AppPath, scratch_name: impl Fn(&str) -> String) -> Option<(AppPathBuf, String)> {
    let final_path = final_path.to_canonical().ok()?;
    let (folder, name) = (final_path.parent()?, final_path.file_name()?);
    let scratch = scratch_name(&name.wire());
    let app = folder.join(AppName::from_app_spelling(&scratch).ok()?).ok()?;
    Some((app, scratch))
}

/// Tells the host the engine is about to write `path` on `volume`
/// (`EngineHost::announce_app_on`): the volume engine's one way to announce a write it holds
/// as an app path.
pub(crate) fn announce_app_on<'a>(host: &EngineHost, volume: &dyn Volume, path: &'a AppPath) -> AnnouncedOnVolume<'a> {
    host.announce_app_on(volume, path)
}
