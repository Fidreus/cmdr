//! What the license says about an update. The updater asks at every step that brings one closer
//! (check, download, install, hand-off), each time anew, so an answer or a choice that arrives in
//! between counts. The rules are licensing's (`licensing/update_terms.rs`).

use std::pin::Pin;

use semver::Version;
use tauri::{AppHandle, Runtime};

use super::manifest::UpdateInfo;
use crate::licensing::{self, HeldUpdateNote, UpdateGate};

/// The license, as far as the updater needs it.
pub(super) trait LicenseTerms: Send + Sync {
    /// Whether `version`, published then, may be installed.
    fn gate(&self, version: &Version, published_at: Option<i64>) -> UpdateGate;
    /// Asks the license server when that's due, which it is sooner once updates ended. Whatever comes
    /// of it, the next [`LicenseTerms::gate`] knows.
    fn hear_from_server(&self) -> Pin<Box<dyn Future<Output = ()> + Send + '_>>;
    /// What the manifest says about when `version` came out, the running one included.
    fn learn_release_date(&self, version: &Version, published_at: Option<i64>);
    fn note_held(&self, version: &Version) -> HeldUpdateNote;
    fn note_installed_unasked(&self, version: &Version);
}

/// The license this install runs on.
pub(super) struct AppLicense<R: Runtime>(pub AppHandle<R>);

impl<R: Runtime> LicenseTerms for AppLicense<R> {
    fn gate(&self, version: &Version, published_at: Option<i64>) -> UpdateGate {
        licensing::update_gate(&self.0, version, published_at)
    }

    fn hear_from_server(&self) -> Pin<Box<dyn Future<Output = ()> + Send + '_>> {
        Box::pin(async {
            if licensing::needs_validation(&self.0)
                && let Err(e) = licensing::validate_license_async(&self.0, None).await
            {
                log::debug!("Going by what's known about the license: {e}");
            }
        })
    }

    fn learn_release_date(&self, version: &Version, published_at: Option<i64>) {
        licensing::learn_release_date(&self.0, version, published_at);
    }

    fn note_held(&self, version: &Version) -> HeldUpdateNote {
        licensing::note_held_update(&self.0, version)
    }

    fn note_installed_unasked(&self, version: &Version) {
        licensing::note_installed_unasked(&self.0, version);
    }
}

impl super::UpdateState {
    /// Whether the license holds `update` back, read now.
    pub(super) fn license_holds(&self, update: &UpdateInfo) -> bool {
        matches!(
            self.license.gate(&update.version, update.published_at),
            UpdateGate::Held { .. }
        )
    }

    /// Call it as an update is installed: one the license can't vouch for is remembered, so it never
    /// costs the person their license.
    pub(super) fn note_installing(&self, update: &UpdateInfo) {
        if self.license.gate(&update.version, update.published_at) == UpdateGate::Unknown {
            self.license.note_installed_unasked(&update.version);
        }
    }
}

#[cfg(test)]
#[path = "license_gate_test.rs"]
pub(super) mod tests;
