//! `CMDR_MOCK_LICENSE`: a license state to look at without a key or a server. Debug and E2E builds only.

use crate::licensing::update_slot::UpdateSlot;
use crate::licensing::update_window::{UpdateWindow, UtcDay};
use crate::licensing::{AppStatus, LicenseType, release_date};

const UPDATES_ENDED: &str = "perpetual_updates_ended";
const VERSION_NOT_COVERED: &str = "perpetual_version_not_covered";

fn mock_value() -> Option<String> {
    std::env::var("CMDR_MOCK_LICENSE")
        .ok()
        .map(|value| value.to_lowercase())
}

/// Whether the update check should find a newer version that the mocked license doesn't include.
pub(crate) fn mocks_ended_updates() -> bool {
    mock_value().is_some_and(|value| value == UPDATES_ENDED)
}

/// The window of the two mocks that have one. What's chosen under a mock is remembered like a real
/// choice, so both ways can be tried.
pub(super) fn mock_update_slot() -> Option<UpdateSlot> {
    let last_day = match mock_value()?.as_str() {
        UPDATES_ENDED => release_date::from_changelog()?,
        VERSION_NOT_COVERED => UtcDay::parse("2026-01-01")?,
        _ => return None,
    };
    Some(UpdateSlot::Mock(UpdateWindow::Until { last_day }))
}

/// Get mock status from environment variable.
///
/// Compiled into debug builds and `playwright-e2e` builds: the i18n screenshot run drives its
/// license surfaces through this on the release-profile E2E binary. Neither ships, so a stray
/// `CMDR_MOCK_LICENSE` can never unlock a user's install.
///
/// Set CMDR_MOCK_LICENSE to one of:
/// - "personal" - No license (no reminder)
/// - "personal_reminder" - No license (shows commercial reminder modal)
/// - "commercial" - Active commercial subscription
/// - "perpetual" - Active perpetual license
/// - "perpetual_updates_ended" - Active perpetual license whose updates ended with this version. The
///   next update check finds a newer one (`updater/mock_check.rs`)
/// - "perpetual_version_not_covered" - Active perpetual license whose updates ended before this version
/// - "expired" - Expired subscription (shows modal)
/// - "expired_no_modal" - Expired subscription (modal already shown)
pub(super) fn get_mock_status() -> Option<AppStatus> {
    match mock_value()?.as_str() {
        "personal" => Some(AppStatus::Personal {
            show_commercial_reminder: false,
        }),
        "personal_reminder" => Some(AppStatus::Personal {
            show_commercial_reminder: true,
        }),
        // Legacy: treat "supporter" / "supporter_reminder" as Personal
        "supporter" => Some(AppStatus::Personal {
            show_commercial_reminder: false,
        }),
        "supporter_reminder" => Some(AppStatus::Personal {
            show_commercial_reminder: true,
        }),
        "commercial" => Some(AppStatus::Commercial {
            license_type: LicenseType::CommercialSubscription,
            organization_name: Some("Test Corporation".to_string()),
            expires_at: Some("2027-01-10T00:00:00Z".to_string()),
        }),
        "perpetual" | UPDATES_ENDED | VERSION_NOT_COVERED => Some(AppStatus::Commercial {
            license_type: LicenseType::CommercialPerpetual,
            organization_name: Some("Perpetual Inc.".to_string()),
            expires_at: None,
        }),
        "expired" => Some(AppStatus::Expired {
            organization_name: Some("Expired Corp".to_string()),
            expired_at: "2026-01-01T00:00:00Z".to_string(),
            show_modal: true,
        }),
        "expired_no_modal" => Some(AppStatus::Expired {
            organization_name: Some("Expired Corp".to_string()),
            expired_at: "2026-01-01T00:00:00Z".to_string(),
            show_modal: false,
        }),
        _ => None,
    }
}
