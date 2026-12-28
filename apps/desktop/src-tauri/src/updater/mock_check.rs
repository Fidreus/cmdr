//! The update check under `CMDR_MOCK_LICENSE=perpetual_updates_ended` (`licensing/mock.rs`): it finds a
//! made-up version the license doesn't include, with no request, so the question and both answers can
//! be tried in a dev build. There's nothing to download, so installing it stops there.

use super::{UpdateCheckOutcome, UpdateCheckTrigger, UpdateState, manifest, run_check};
use crate::server_request::ServerRequestError;

const PLATFORM_KEY: &str = "mock";

pub(super) async fn run(
    trigger: UpdateCheckTrigger,
    state: &UpdateState,
    current_version: &str,
) -> Result<UpdateCheckOutcome, ServerRequestError> {
    let body = serde_json::json!({
        "version": "99.0.0",
        "pub_date": "2099-01-01T00:00:00Z",
        "platforms": { PLATFORM_KEY: { "url": "https://example.invalid/Cmdr", "signature": "mock" } },
    });
    let keys = [PLATFORM_KEY.to_string()];
    run_check(trigger, state, None, current_version, &keys, || async move {
        manifest::parse(body.to_string().as_bytes()).map_err(ServerRequestError::unexpected)
    })
    .await
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::licensing::{self, AppStatus, HoldReason, UpdateChoice};

    /// The whole story a person can click through in a dev build, by its commands.
    #[tokio::test]
    async fn the_mocked_license_asks_and_takes_both_answers() {
        let _data = crate::test_support::isolate_secrets();
        // SAFETY: nextest gives this test its own process, and nothing else runs in it yet.
        unsafe { std::env::set_var("CMDR_MOCK_LICENSE", "perpetual_updates_ended") };
        let app = tauri::test::mock_app();
        let app = app.handle();
        app.plugin(tauri_plugin_store::Builder::default().build())
            .expect("the store plugin registers on a mock app");
        tauri_specta::Builder::<tauri::test::MockRuntime>::new()
            .events(tauri_specta::collect_events![licensing::UpdateTermsChanged])
            .mount_events(app);
        let state = UpdateState::for_app(app);
        assert!(licensing::mocks_ended_updates());
        let check = || run(UpdateCheckTrigger::Command, &state, "0.66.0");
        let held = |outcome: UpdateCheckOutcome| match outcome {
            UpdateCheckOutcome::HeldByLicense { reason, ask, .. } => Some((reason, ask)),
            _ => None,
        };

        let first = held(check().await.expect("no request to miss"));
        assert_eq!(first, Some((HoldReason::AwaitingChoice, true)));
        licensing::mark_update_question_shown(app, "99.0.0");
        let second = held(check().await.expect("no request to miss"));
        assert_eq!(second, Some((HoldReason::AwaitingChoice, false)));

        licensing::choose_updates(app, UpdateChoice::StayOnVersion);
        let staying = held(check().await.expect("no request to miss"));
        assert_eq!(staying, Some((HoldReason::StayingOnVersion, false)));
        assert!(matches!(licensing::get_app_status(app), AppStatus::Commercial { .. }));

        licensing::choose_updates(app, UpdateChoice::PersonalUse);
        assert!(matches!(
            check().await.expect("no request to miss"),
            UpdateCheckOutcome::Available { .. }
        ));

        // SAFETY: as above; the check's futures are done.
        unsafe { std::env::set_var("CMDR_MOCK_LICENSE", "perpetual_version_not_covered") };
        assert!(matches!(licensing::get_app_status(app), AppStatus::Personal { .. }));
    }
}
