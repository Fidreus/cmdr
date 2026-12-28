//! The license's word on updates: whether one may be installed, what the windows show about it, and
//! the person's choice. The rules are `update_window.rs`'s; which license they're about is
//! `app_status.rs`'s, so the title, Settings, and the updater can't disagree.

use semver::Version;
use serde::Serialize;
use tauri::{AppHandle, Runtime};

use crate::licensing::app_status::{self, mark_commercial_reminder_dismissed, refresh_window_title};
use crate::licensing::license_key::own_license_info;
use crate::licensing::managed_key;
use crate::licensing::release_date;
use crate::licensing::update_slot::{self, LicenseBinding, UpdateSlot, tell_windows};
use crate::licensing::update_window::{UpdateChoice, UpdateGate, UpdateRecord, UpdateWindow, UtcDay};

/// What the windows show about the updates of the license in force.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct UpdateTerms {
    pub window: UpdateWindow,
    /// The organization manages the license, so only its IT team can renew it.
    pub managed: bool,
    /// A version came out that this license doesn't include. ❗ Told by the versions, never the clock.
    pub has_ended: bool,
    /// Whether the license covers the version that runs. When not, it runs as Personal.
    pub covers_running_version: bool,
    pub choice: Option<UpdateChoice>,
    /// A version the license doesn't cover that's already installed and starts at the next launch
    /// (macOS), so no choice can stop it.
    pub starts_next: Option<String>,
}

/// `None`: nothing to show or ask. Personal, a subscription, an expired license, or one that doesn't
/// work. `installed`: what `updater::UpdateState` installed and the next launch starts.
pub fn update_terms<R: Runtime>(app: &AppHandle<R>, installed: Option<(&Version, Option<i64>)>) -> Option<UpdateTerms> {
    let slot = app_status::update_slot(app)?;
    let record = slot.read(app);
    let covers_running_version = app_status::covers_running(app, &record);
    let starts_next = installed
        .filter(|(version, published_at)| !record.covers(&version.to_string(), day_of(*published_at)))
        .map(|(version, _)| version.to_string());
    Some(UpdateTerms {
        window: record.window,
        managed: slot.is_managed(),
        has_ended: app_status::updates_have_ended(app, &record),
        covers_running_version,
        choice: record.choice,
        starts_next,
    })
}

/// At launch, before anything asks what the license is worth: a license nothing is remembered about was
/// entered in a Cmdr from before update windows. That one installs every version and asks nobody, so
/// the version it got the person to keeps the commercial license. While the organization's license is in
/// force, the person's own waits unread.
pub fn start_update_record<R: Runtime>(app: &AppHandle<R>) {
    if managed_key::is_managed() {
        return;
    }
    if let Some(info) = own_license_info(app) {
        let from_an_older_cmdr = UpdateRecord {
            installed_unasked: Some(release_date::running().to_string()),
            ..UpdateRecord::default()
        };
        update_slot::start_own(app, &LicenseBinding::of(&info.transaction_id), from_an_older_cmdr);
    }
}

fn day_of(published_at: Option<i64>) -> Option<UtcDay> {
    published_at.and_then(UtcDay::of_unix)
}

/// Whether the license lets `version`, published then, be installed.
pub fn update_gate<R: Runtime>(app: &AppHandle<R>, version: &Version, published_at: Option<i64>) -> UpdateGate {
    let Some(slot) = app_status::update_slot(app) else {
        return UpdateGate::Included;
    };
    let record = slot.read(app);
    record.gate(
        &version.to_string(),
        day_of(published_at),
        app_status::covers_running(app, &record),
    )
}

/// What the manifest says about when `version` came out.
pub fn learn_release_date<R: Runtime>(app: &AppHandle<R>, version: &Version, published_at: Option<i64>) {
    release_date::learn(app, version, published_at);
}

/// An update waits: remembers it, and says whether to ask about it and whose license it is.
pub fn note_held_update<R: Runtime>(app: &AppHandle<R>, version: &Version) -> HeldUpdateNote {
    let Some(slot) = app_status::update_slot(app) else {
        return HeldUpdateNote::default();
    };
    HeldUpdateNote {
        ask: slot.change(app, |record| record.hold(&version.to_string())),
        managed: slot.is_managed(),
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct HeldUpdateNote {
    pub ask: bool,
    pub managed: bool,
}

/// The question about `version` is on screen, so it's asked.
pub fn mark_update_question_shown<R: Runtime>(app: &AppHandle<R>, version: &str) {
    let Some(slot) = app_status::update_slot(app) else {
        return;
    };
    slot.change(app, |record| {
        if let Some(held) = record.held.as_mut().filter(|held| held.version == version) {
            held.asked = true;
        }
    });
}

/// Cmdr installs `version` without knowing whether the license includes it.
pub fn note_installed_unasked<R: Runtime>(app: &AppHandle<R>, version: &Version) {
    if let Some(slot) = app_status::update_slot(app) {
        slot.change(app, |record| record.installed_unasked = Some(version.to_string()));
    }
}

/// The person's choice, first or changed. The main window hears it and checks for updates.
pub fn choose_updates<R: Runtime>(app: &AppHandle<R>, choice: UpdateChoice) {
    let Some(slot) = app_status::update_slot(app) else {
        return;
    };
    slot.change(app, |record| record.choice = Some(choice));
    // They said just now that it's for personal use, so the reminder waits its month.
    if choice == UpdateChoice::PersonalUse && matches!(slot, UpdateSlot::Own(_)) {
        mark_commercial_reminder_dismissed(app);
    }
    refresh_window_title(app);
    tell_windows(app, true);
}
