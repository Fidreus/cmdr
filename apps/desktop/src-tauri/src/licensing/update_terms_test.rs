//! The end of updates from a signed answer to what every surface shows, against a stand-in server.
//! The version that runs is the real one, so the windows here are ages before or after it.

use crate::licensing::update_window::UpdateWindow;
use base64::{Engine, engine::general_purpose::STANDARD as BASE64};
use ed25519_dalek::Signer;
use semver::Version;
use serde_json::{Value, json};
use tauri::test::MockRuntime;
use tauri::{App, AppHandle};
use wiremock::matchers::path;
use wiremock::{Mock, MockServer, Request, ResponseTemplate};

use super::app_status::{
    commit_license, get_app_status, get_window_title, managed_license_state, reset_license, validate_license_async,
};
use super::key_storage::license_store;
use super::validation_client::TEST_SERVER_URL;
use super::verification::tests::{keyed_answer, test_only_dev_k2};
use super::*;
use crate::test_support::{TestDir, isolate_secrets};

const COVERS_IT: &str = "2999-12-31";
const LONG_AGO: &str = "2020-01-01";
/// 3000-06-01, after both.
const NEXT_RELEASE: Option<i64> = Some(32_516_726_400);
const PERPETUAL: &str = "commercial_perpetual";

struct Setup {
    data: TestDir,
    app: App<MockRuntime>,
    server: MockServer,
}

fn launch() -> App<MockRuntime> {
    license_key::clear_license_cache();
    let app = tauri::test::mock_app();
    app.handle()
        .plugin(tauri_plugin_store::Builder::default().build())
        .expect("the store plugin registers on a mock app");
    tauri_specta::Builder::<MockRuntime>::new()
        .events(tauri_specta::collect_events![ManagedLicenseChanged, UpdateTermsChanged])
        .mount_events(app.handle());
    app
}

async fn setup() -> Setup {
    let data = isolate_secrets();
    // SAFETY: nextest gives this test its own process, and nothing else runs in it yet.
    unsafe { std::env::set_var("CMDR_MANAGED_PREFS_FILE", data.join("managed.plist")) };
    let server = MockServer::start().await;
    TEST_SERVER_URL.set(server.uri()).expect("one server per test process");
    Setup {
        data,
        app: launch(),
        server,
    }
}

/// A made-up license, signed by the public test key.
fn license(license_type: &str, transaction_id: &str) -> String {
    let payload = json!({
        "email": "test_user_1@example.com",
        "transactionId": transaction_id,
        "issuedAt": "2026-10-05T12:00:00.000Z",
        "type": license_type,
        "organizationName": "Test Org",
    })
    .to_string();
    let signature = test_only_dev_k2().sign(format!("cmdr-license-v2\nk2\n{payload}").as_bytes());
    format!(
        "v2.k2.{}.{}",
        BASE64.encode(&payload),
        BASE64.encode(signature.to_bytes())
    )
}

const OWN: &str = "manual-TESTOWN00001";
const OTHER: &str = "manual-TESTOWN00002";
const ORG: &str = "manual-TESTORG00001";

impl Setup {
    fn app(&self) -> &AppHandle<MockRuntime> {
        self.app.handle()
    }

    /// The server's word on updates from now on. `None`: the answer has no such field.
    async fn server_says(&self, license_type: &'static str, updates_until: Option<Value>) {
        self.server_answers("active", license_type, updates_until).await;
    }

    async fn server_answers(&self, status: &'static str, license_type: &'static str, updates_until: Option<Value>) {
        self.server.reset().await;
        Mock::given(path("/validate"))
            .respond_with(move |request: &Request| {
                let asked: Value = serde_json::from_slice(&request.body).expect("the app sends JSON");
                let mut answer = json!({
                    "transactionId": asked["transactionId"],
                    "nonce": asked["nonce"],
                    "status": status,
                    "type": license_type,
                    "organizationName": "Test Org",
                    "expiresAt": null,
                    "kid": "k2",
                    "signedAt": "2026-12-05T12:00:00.000Z",
                });
                if let Some(until) = &updates_until {
                    answer["updatesUntil"] = until.clone();
                }
                let (payload, signature) = keyed_answer("k2", &test_only_dev_k2(), &answer.to_string());
                ResponseTemplate::new(200).set_body_json(json!({
                    "signedAnswer": { "payload": payload, "signature": signature },
                }))
            })
            .mount(&self.server)
            .await;
    }

    /// Enters a key the way the dialog does: ask the server, then keep it. Answers what the dialog
    /// decides on.
    async fn activate(&self, license_type: &str, transaction_id: &str) -> AppStatus {
        let answered = validate_license_async(self.app(), Some(transaction_id))
            .await
            .expect("the server answers");
        commit_license(self.app(), &license(license_type, transaction_id), None).expect("stored");
        answered
    }

    /// The weekly question, a week later.
    async fn weekly_check(&self) -> AppStatus {
        let store = license_store(self.app()).expect("the store");
        store.delete("last_validation_timestamp");
        validate_license_async(self.app(), None)
            .await
            .expect("the server answers")
    }

    fn terms(&self) -> Option<UpdateTerms> {
        update_terms(self.app(), None)
    }

    fn gate(&self) -> UpdateGate {
        update_gate(self.app(), &next_version(), NEXT_RELEASE)
    }

    fn push_managed_key(&self, key: Option<&str>) {
        let mut dictionary = plist::Dictionary::new();
        if let Some(key) = key {
            dictionary.insert("LicenseKey".into(), plist::Value::String(key.into()));
        }
        plist::Value::Dictionary(dictionary)
            .to_file_xml(self.data.join("managed.plist"))
            .expect("write the managed preferences");
        crate::managed_policy::refresh();
    }
}

fn is_commercial(status: &AppStatus) -> bool {
    matches!(status, AppStatus::Commercial { .. })
}

fn holds_for(gate: UpdateGate) -> Option<HoldReason> {
    match gate {
        UpdateGate::Held { reason, .. } => Some(reason),
        _ => None,
    }
}

fn next_version() -> Version {
    Version::new(999, 0, 0)
}

#[tokio::test]
async fn the_window_is_kept_and_an_answer_without_one_leaves_it() {
    let mut setup = setup().await;
    setup.server_says(PERPETUAL, Some(json!(COVERS_IT))).await;
    setup.activate(PERPETUAL, OWN).await;
    let until = |setup: &Setup| serde_json::to_value(setup.terms().expect("a license").window).expect("JSON");
    assert_eq!(until(&setup), json!({ "kind": "until", "lastDay": COVERS_IT }));

    for says_nothing in [None, Some(json!("soon"))] {
        setup.server_says(PERPETUAL, says_nothing).await;
        setup.weekly_check().await;
        assert_eq!(until(&setup), json!({ "kind": "until", "lastDay": COVERS_IT }));
    }

    setup.app = launch();
    assert_eq!(
        until(&setup),
        json!({ "kind": "until", "lastDay": COVERS_IT }),
        "after a restart"
    );

    setup.server_says(PERPETUAL, Some(Value::Null)).await;
    setup.weekly_check().await;
    assert_eq!(until(&setup), json!({ "kind": "forever" }));
}

/// An old server, or none: nothing is held back, and nobody loses anything.
#[tokio::test]
async fn an_unknown_window_holds_nothing() {
    let setup = setup().await;
    setup.server_says(PERPETUAL, None).await;
    setup.activate(PERPETUAL, OWN).await;

    assert!(is_commercial(&get_app_status(setup.app())));
    assert_eq!(setup.gate(), UpdateGate::Unknown);
    let terms = setup.terms().expect("a license");
    assert_eq!(terms.window, UpdateWindow::Unknown);
    assert!(!terms.has_ended && terms.covers_running_version);
}

/// The license is still good for the version that runs, so everything stays as it was until they
/// choose, and either choice can be changed.
#[tokio::test]
async fn a_newer_version_waits_and_the_license_stays_commercial() {
    let setup = setup().await;
    let app = setup.app();
    setup.server_says(PERPETUAL, Some(json!(COVERS_IT))).await;
    setup.activate(PERPETUAL, OWN).await;
    assert!(!setup.terms().expect("a license").has_ended, "nothing came out yet");

    assert_eq!(holds_for(setup.gate()), Some(HoldReason::AwaitingChoice));
    assert!(note_held_update(app, &next_version()).ask);
    assert!(setup.terms().expect("a license").has_ended);
    mark_update_question_shown(app, "998.0.0");
    assert!(
        note_held_update(app, &next_version()).ask,
        "that was about another version"
    );
    mark_update_question_shown(app, &next_version().to_string());
    assert!(!note_held_update(app, &next_version()).ask);
    assert!(is_commercial(&get_app_status(app)));

    choose_updates(app, UpdateChoice::PersonalUse);
    assert_eq!(setup.gate(), UpdateGate::PersonalUse);
    assert!(is_commercial(&get_app_status(app)), "this version is still covered");

    choose_updates(app, UpdateChoice::StayOnVersion);
    assert_eq!(holds_for(setup.gate()), Some(HoldReason::StayingOnVersion));
    assert_eq!(
        setup.terms().expect("a license").choice,
        Some(UpdateChoice::StayOnVersion)
    );
}

/// Every surface that reads the status follows, and the license itself is still there to renew.
#[tokio::test]
async fn a_version_from_after_the_window_runs_as_personal() {
    let mut setup = setup().await;
    setup.server_says(PERPETUAL, Some(json!(LONG_AGO))).await;

    let answered = setup.activate(PERPETUAL, OWN).await;

    assert!(
        is_commercial(&answered),
        "a good license, or the dialog would refuse the key"
    );
    for _ in 0..2 {
        let status = get_app_status(setup.app());
        assert!(matches!(status, AppStatus::Personal { .. }));
        let locale = crate::intl::native_strings::lock_active_locale_for_tests();
        crate::intl::set_language_preference(Some("en".to_string()));
        assert_eq!(get_window_title(&status), "Cmdr – Personal use only");
        drop(locale);
        let terms = setup.terms().expect("still their license");
        assert!(terms.has_ended && !terms.covers_running_version);
        assert!(get_license_info(setup.app()).is_some());
        assert_eq!(
            setup.gate(),
            UpdateGate::PersonalUse,
            "nothing more to lose, so nothing to ask"
        );
        setup.app = launch();
    }

    // Staying on a version that's past the window can't make it commercial again.
    choose_updates(setup.app(), UpdateChoice::StayOnVersion);
    assert_eq!(holds_for(setup.gate()), Some(HoldReason::StayingOnVersion));
    assert!(!is_commercial(&get_app_status(setup.app())));
}

/// They said it's for personal use a moment ago, so the monthly reminder starts its month over.
#[tokio::test]
async fn choosing_personal_use_brings_no_reminder_right_away() {
    let setup = setup().await;
    let app = setup.app();
    setup.server_says(PERPETUAL, Some(json!(LONG_AGO))).await;
    setup.activate(PERPETUAL, OWN).await;
    let store = license_store(app).expect("the store");
    store.set("commercial_reminder_last_dismissed", 1);
    let reminds = || {
        matches!(
            get_app_status(app),
            AppStatus::Personal {
                show_commercial_reminder: true
            }
        )
    };
    assert!(reminds());

    choose_updates(app, UpdateChoice::PersonalUse);

    assert!(!reminds());
}

#[tokio::test]
async fn a_renewal_brings_the_license_and_the_updates_back_with_no_click() {
    let setup = setup().await;
    for (choice, renewed) in [
        (UpdateChoice::PersonalUse, json!(COVERS_IT)),
        (UpdateChoice::StayOnVersion, Value::Null),
    ] {
        reset_license(setup.app());
        setup.server_says(PERPETUAL, Some(json!(LONG_AGO))).await;
        setup.activate(PERPETUAL, OWN).await;
        choose_updates(setup.app(), choice);
        assert!(!is_commercial(&get_app_status(setup.app())));

        setup.server_says(PERPETUAL, Some(renewed)).await;
        let answered = setup.weekly_check().await;

        assert!(is_commercial(&answered));
        assert!(is_commercial(&get_app_status(setup.app())));
        let terms = setup.terms().expect("a license");
        assert_eq!((terms.choice, terms.has_ended), (None, false));
        assert_eq!(
            update_gate(setup.app(), &next_version(), Some(1_900_000_000)),
            UpdateGate::Included
        );
    }
}

/// A running subscription gets every update, whatever date a server names, and Personal has no window.
#[tokio::test]
async fn a_subscription_and_personal_never_see_any_of_it() {
    let setup = setup().await;
    let app = setup.app();
    assert_eq!(setup.terms(), None);
    assert_eq!(setup.gate(), UpdateGate::Included);

    setup
        .server_says("commercial_subscription", Some(json!(LONG_AGO)))
        .await;
    setup.activate("commercial_subscription", OWN).await;
    assert!(is_commercial(&get_app_status(app)));
    assert_eq!(setup.terms(), None);
    assert_eq!(setup.gate(), UpdateGate::Included);
    choose_updates(app, UpdateChoice::StayOnVersion);
    assert_eq!(setup.gate(), UpdateGate::Included);
}

/// Another key is another license: its own window, and no choice yet. A removed one leaves nothing.
#[tokio::test]
async fn neither_the_window_nor_the_choice_outlives_its_license() {
    let setup = setup().await;
    let app = setup.app();
    setup.server_says(PERPETUAL, Some(json!(LONG_AGO))).await;
    setup.activate(PERPETUAL, OWN).await;
    choose_updates(app, UpdateChoice::StayOnVersion);

    setup.server_says(PERPETUAL, None).await;
    setup.activate(PERPETUAL, OTHER).await;
    let terms = setup.terms().expect("a license");
    assert_eq!((terms.window, terms.choice), (UpdateWindow::Unknown, None));
    assert!(is_commercial(&get_app_status(app)));

    choose_updates(app, UpdateChoice::StayOnVersion);
    reset_license(app);
    assert_eq!(setup.terms(), None);
    assert!(!license_store(app).expect("the store").has("update_windows"));

    // The first one again starts over too.
    commit_license(app, &license(PERPETUAL, OWN), None).expect("stored");
    assert_eq!(setup.terms().expect("a license").choice, None);
}

/// The server knows the key being entered isn't good, so the license they have keeps its choice.
#[tokio::test]
async fn an_answer_about_another_key_leaves_this_ones_choice() {
    let setup = setup().await;
    setup.server_says(PERPETUAL, Some(json!(COVERS_IT))).await;
    setup.activate(PERPETUAL, OWN).await;
    choose_updates(setup.app(), UpdateChoice::StayOnVersion);
    let before = setup.terms();

    setup.server_says(PERPETUAL, Some(json!(LONG_AGO))).await;
    validate_license_async(setup.app(), Some(OTHER))
        .await
        .expect("the server answers");

    assert_eq!(setup.terms(), before);
}

/// The organization's license has its own window and its own choice, and the person's waits untouched.
#[tokio::test]
async fn the_organizations_license_keeps_its_own_window_and_choice() {
    let setup = setup().await;
    let app = setup.app();
    setup.server_says(PERPETUAL, Some(json!(COVERS_IT))).await;
    setup.activate(PERPETUAL, OWN).await;
    choose_updates(app, UpdateChoice::StayOnVersion);
    let own = setup.terms();

    setup.push_managed_key(Some(&license(PERPETUAL, ORG)));
    let terms = setup.terms().expect("the organization's");
    assert!(terms.managed);
    assert_eq!((terms.window, terms.choice), (UpdateWindow::Unknown, None));

    setup.server_says(PERPETUAL, Some(json!(LONG_AGO))).await;
    managed_activation::one_round_for_test(app).await;
    // Runs as Personal with no popup, and Settings doesn't call the key broken.
    assert!(matches!(
        get_app_status(app),
        AppStatus::Personal {
            show_commercial_reminder: false
        }
    ));
    assert_eq!(managed_license_state(app), Some(ManagedLicenseState::Active));
    choose_updates(app, UpdateChoice::PersonalUse);
    assert_eq!(
        setup.terms().expect("the organization's").choice,
        Some(UpdateChoice::PersonalUse)
    );

    // IT rolls out another key: nothing carries over.
    setup.push_managed_key(Some(&license(PERPETUAL, "manual-TESTORG00002")));
    let terms = setup.terms().expect("the organization's");
    assert_eq!((terms.window, terms.choice), (UpdateWindow::Unknown, None));

    setup.push_managed_key(None);
    assert_eq!(setup.terms(), own);
}

/// Cmdr updated itself while nobody could say whether the license includes it, then the answer comes.
#[tokio::test]
async fn a_version_cmdr_installed_without_asking_stays_commercial() {
    let setup = setup().await;
    let app = setup.app();
    setup.server_says(PERPETUAL, None).await;
    setup.activate(PERPETUAL, OWN).await;
    let running = Version::parse(env!("CARGO_PKG_VERSION")).expect("semver");
    note_installed_unasked(app, &running);

    setup.server_says(PERPETUAL, Some(json!(LONG_AGO))).await;
    assert!(is_commercial(&setup.weekly_check().await));

    assert!(setup.terms().expect("a license").covers_running_version);
    assert_eq!(
        holds_for(setup.gate()),
        Some(HoldReason::AwaitingChoice),
        "the next one asks"
    );
}

/// The Cmdr they had knew nothing of windows, so it updated itself past one and asked nobody. This is
/// the first launch of what it installed, and the date comes later.
#[tokio::test]
async fn a_version_an_older_cmdr_installed_stays_commercial() {
    let mut setup = setup().await;
    setup.server_says(PERPETUAL, None).await;
    setup.activate(PERPETUAL, OWN).await;
    let store = license_store(setup.app()).expect("the store");
    store.delete("update_windows");
    store.save().expect("saved");

    for _ in 0..2 {
        setup.app = launch();
        start_update_record(setup.app());
        setup.server_says(PERPETUAL, Some(json!(LONG_AGO))).await;
        assert!(is_commercial(&setup.weekly_check().await));
    }
    assert_eq!(
        holds_for(setup.gate()),
        Some(HoldReason::AwaitingChoice),
        "the next one asks"
    );
}

/// A key entered in this Cmdr is about the version that was already here, so a relaunch before the
/// server answers doesn't make that version part of the license.
#[tokio::test]
async fn entering_a_key_offline_does_not_add_the_running_version_to_the_license() {
    let mut setup = setup().await;
    commit_license(setup.app(), &license(PERPETUAL, OWN), None).expect("stored");
    setup.app = launch();
    start_update_record(setup.app());
    assert!(is_commercial(&get_app_status(setup.app())), "nobody knows yet");

    setup.server_says(PERPETUAL, Some(json!(LONG_AGO))).await;
    assert!(!is_commercial(&setup.weekly_check().await));
}

/// Someone who just paid shouldn't wait a week for it to count, nor be asked about an old end.
#[tokio::test]
async fn once_updates_ended_a_renewal_is_asked_about_sooner_than_weekly() {
    let setup = setup().await;
    let app = setup.app();
    let answered_ago = |seconds: u64| {
        let store = license_store(app).expect("the store");
        store.set("last_validation_timestamp", app_status::current_timestamp() - seconds);
    };
    setup.server_says(PERPETUAL, Some(json!(COVERS_IT))).await;
    setup.activate(PERPETUAL, OWN).await;
    answered_ago(2 * 24 * 60 * 60);
    assert!(!needs_validation(app), "weekly while nothing ended");

    note_held_update(app, &next_version());
    assert!(needs_validation(app));
    answered_ago(5);
    assert!(!needs_validation(app), "not at every glance");
}

/// The clock ran ahead when the server last answered. Fixed now, that stamp is years off.
#[tokio::test]
async fn an_answer_stamped_in_the_future_does_not_keep_a_renewal_away() {
    let setup = setup().await;
    let app = setup.app();
    setup.server_says(PERPETUAL, Some(json!(COVERS_IT))).await;
    setup.activate(PERPETUAL, OWN).await;
    assert!(!needs_validation(app));

    let store = license_store(app).expect("the store");
    store.set(
        "last_validation_timestamp",
        app_status::current_timestamp() + 1_000_000_000,
    );

    assert!(needs_validation(app));
}

/// The windows hear of an answer that changes what the license is worth while Cmdr runs.
#[tokio::test]
async fn an_answer_that_ends_the_license_reaches_the_windows() {
    use tauri::Listener as _;
    let setup = setup().await;
    let app = setup.app();
    setup.server_says(PERPETUAL, Some(json!(COVERS_IT))).await;
    setup.activate(PERPETUAL, OWN).await;
    let heard = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let counter = heard.clone();
    app.listen_any("update-terms-changed", move |_| {
        counter.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
    });
    setup.weekly_check().await;
    assert_eq!(heard.load(std::sync::atomic::Ordering::SeqCst), 0, "nothing new");

    setup.server_answers("invalid", PERPETUAL, None).await;
    assert!(!is_commercial(&setup.weekly_check().await));
    assert_eq!(heard.load(std::sync::atomic::Ordering::SeqCst), 1);
}

/// macOS writes the update into the bundle, so it starts at the next launch whatever they choose now.
#[tokio::test]
async fn an_installed_version_past_the_window_is_named() {
    let setup = setup().await;
    let app = setup.app();
    setup.server_says(PERPETUAL, Some(json!(COVERS_IT))).await;
    setup.activate(PERPETUAL, OWN).await;
    let starts_next = |published| {
        update_terms(app, Some((&next_version(), published)))
            .expect("a license")
            .starts_next
    };
    assert_eq!(starts_next(NEXT_RELEASE), Some("999.0.0".to_string()));
    assert_eq!(starts_next(Some(1_900_000_000)), None, "covered");
    assert_eq!(starts_next(None), None, "unknown");
}

/// The manifest's date for the running version wins over the changelog's.
#[tokio::test]
async fn the_running_version_goes_by_the_date_it_was_published() {
    let setup = setup().await;
    let app = setup.app();
    setup.server_says(PERPETUAL, Some(json!(LONG_AGO))).await;
    setup.activate(PERPETUAL, OWN).await;
    assert!(!is_commercial(&get_app_status(app)));

    let running = Version::parse(env!("CARGO_PKG_VERSION")).expect("semver");
    learn_release_date(app, &running, Some(1_500_000_000));

    assert!(is_commercial(&get_app_status(app)), "2017 is before 2020");
}
