//! The license at every step of an update, with licensing itself faked.

use std::path::PathBuf;
use std::pin::Pin;
use std::sync::{Arc, Mutex};

use super::*;
use crate::ignore_poison::IgnorePoison;
use crate::licensing::{HoldReason, UtcDay};
use crate::managed_policy::testing::{DISABLE_UPDATES, MAX_UPDATE_VERSION, forcing, from_values, override_for_test};
use crate::updater::{
    DownloadedUpdate, UpdateCheckOutcome, UpdateCheckTrigger, UpdateDownloadError, UpdateInstallError, UpdateState,
    handoff, manifest, note_installed_into_bundle, offer_to_download, run_check, staged_to_install,
};

/// What the license says, changed by the tests between two steps.
#[derive(Clone)]
pub(in crate::updater) struct FakeLicense(Arc<Mutex<Said>>);

struct Said {
    gate: UpdateGate,
    ask: bool,
    managed: bool,
    asked_about: Vec<Option<i64>>,
    learned: Vec<(String, Option<i64>)>,
    installed_unasked: Vec<String>,
    held: bool,
    /// What the gate says once the license server was asked. `None`: no news.
    server_says: Option<UpdateGate>,
}

impl FakeLicense {
    fn saying(gate: UpdateGate) -> Self {
        Self(Arc::new(Mutex::new(Said {
            gate,
            ask: true,
            managed: false,
            asked_about: Vec::new(),
            learned: Vec::new(),
            installed_unasked: Vec::new(),
            held: false,
            server_says: None,
        })))
    }

    fn now_says(&self, gate: UpdateGate) {
        self.0.lock_ignore_poison().gate = gate;
    }

    fn installed_unasked(&self) -> Vec<String> {
        self.0.lock_ignore_poison().installed_unasked.clone()
    }
}

impl LicenseTerms for FakeLicense {
    fn gate(&self, _version: &Version, published_at: Option<i64>) -> UpdateGate {
        let mut said = self.0.lock_ignore_poison();
        said.asked_about.push(published_at);
        said.gate
    }

    fn learn_release_date(&self, version: &Version, published_at: Option<i64>) {
        self.0
            .lock_ignore_poison()
            .learned
            .push((version.to_string(), published_at));
    }

    fn hear_from_server(&self) -> Pin<Box<dyn Future<Output = ()> + Send + '_>> {
        Box::pin(async {
            let mut said = self.0.lock_ignore_poison();
            // Like the real one, which only asks this early once an update was held.
            if said.held
                && let Some(gate) = said.server_says.take()
            {
                said.gate = gate;
            }
        })
    }

    fn note_held(&self, _version: &Version) -> HeldUpdateNote {
        let mut said = self.0.lock_ignore_poison();
        said.held = true;
        HeldUpdateNote {
            ask: said.ask,
            managed: said.managed,
        }
    }

    fn note_installed_unasked(&self, version: &Version) {
        self.0.lock_ignore_poison().installed_unasked.push(version.to_string());
    }
}

impl UpdateState {
    /// For the tests that aren't about the license: it includes everything.
    pub(in crate::updater) fn new() -> Self {
        Self::with_license(FakeLicense::saying(UpdateGate::Included))
    }
}

const LAST_DAY: &str = "2027-10-21";
const PUBLISHED: &str = "2027-12-01T00:00:00Z";
const PUBLISHED_UNIX: i64 = 1_827_619_200;

fn held(reason: HoldReason) -> UpdateGate {
    UpdateGate::Held {
        reason,
        last_day: UtcDay::parse(LAST_DAY).expect("a day"),
    }
}

async fn check(state: &UpdateState, offered: &str) -> UpdateCheckOutcome {
    let keys = ["test".to_string()];
    let body = serde_json::json!({
        "version": offered,
        "pub_date": PUBLISHED,
        "platforms": { "test": { "url": "https://example.invalid/Cmdr", "signature": "sig" } },
    });
    run_check(UpdateCheckTrigger::Poll, state, None, "0.69.0", &keys, || async move {
        Ok(manifest::parse(body.to_string().as_bytes()).expect("a manifest"))
    })
    .await
    .expect("an answer")
}

fn downloaded(state: &UpdateState, file: PathBuf) {
    state.slots().downloaded = Some(DownloadedUpdate {
        offer: update(),
        file,
        pubkey: "key",
    });
}

fn update() -> UpdateInfo {
    UpdateInfo {
        version: Version::new(0, 70, 0),
        platform_key: "test".into(),
        url: "https://example.invalid/Cmdr".into(),
        signature: "sig".into(),
        security_advisories: None,
        published_at: Some(PUBLISHED_UNIX),
    }
}

#[tokio::test]
async fn a_held_update_is_named_and_not_offered() {
    for reason in [HoldReason::AwaitingChoice, HoldReason::StayingOnVersion] {
        let license = FakeLicense::saying(held(reason));
        let state = UpdateState::with_license(license.clone());

        assert_eq!(
            check(&state, "0.70.0").await,
            UpdateCheckOutcome::HeldByLicense {
                available: "0.70.0".into(),
                last_day: UtcDay::parse(LAST_DAY).expect("a day"),
                reason,
                managed: false,
                ask: reason == HoldReason::AwaitingChoice,
                staged_withdrawn: false,
            }
        );

        assert_eq!(
            offer_to_download(&state).await.expect_err("nothing offered"),
            UpdateDownloadError::NothingOffered
        );
        let asked_about = license.0.lock_ignore_poison().asked_about.clone();
        assert!(
            asked_about.iter().all(|published| *published == Some(PUBLISHED_UNIX)) && !asked_about.is_empty(),
            "about when it was published: {asked_about:?}"
        );
    }
}

/// They renewed since the last weekly answer: the question would name an end that's no longer true.
#[tokio::test]
async fn a_renewal_the_server_knows_of_comes_before_the_question() {
    let license = FakeLicense::saying(held(HoldReason::AwaitingChoice));
    license.0.lock_ignore_poison().server_says = Some(UpdateGate::Included);
    let state = UpdateState::with_license(license);

    assert_eq!(
        check(&state, "0.70.0").await,
        UpdateCheckOutcome::Available {
            version: "0.70.0".into()
        }
    );
    assert!(offer_to_download(&state).await.is_ok());
}

#[tokio::test]
async fn every_other_answer_offers_the_update() {
    for gate in [UpdateGate::Included, UpdateGate::Unknown, UpdateGate::PersonalUse] {
        let state = UpdateState::with_license(FakeLicense::saying(gate));
        assert!(
            matches!(check(&state, "0.70.0").await, UpdateCheckOutcome::Available { .. }),
            "{gate:?}"
        );
        assert!(offer_to_download(&state).await.is_ok(), "{gate:?}");
    }
}

/// The manifest dates the running version too, which is how an install by hand learns its own date.
#[tokio::test]
async fn a_check_learns_when_versions_came_out_even_with_nothing_newer() {
    let license = FakeLicense::saying(UpdateGate::Included);
    let state = UpdateState::with_license(license.clone());
    assert_eq!(check(&state, "0.69.0").await, UpdateCheckOutcome::UpToDate);
    assert_eq!(
        license.0.lock_ignore_poison().learned,
        [("0.69.0".to_string(), Some(PUBLISHED_UNIX))]
    );
}

/// The organization's update policy answers first, so nobody is asked about an update their IT holds.
#[tokio::test]
async fn the_organizations_policy_comes_before_the_question() {
    let ceiling = from_values(&[(MAX_UPDATE_VERSION, plist::Value::String("0.69".into()))]);
    for policy in [forcing(&[DISABLE_UPDATES]), ceiling] {
        let _policy = override_for_test(policy);
        let license = FakeLicense::saying(held(HoldReason::AwaitingChoice));
        let state = UpdateState::with_license(license);
        assert!(matches!(
            check(&state, "0.70.0").await,
            UpdateCheckOutcome::UpdatesDisabledByPolicy { .. } | UpdateCheckOutcome::HeldByPolicy { .. }
        ));
    }
}

/// The server's answer about the window, or the person's "stay", lands between two steps.
#[tokio::test]
async fn an_answer_that_arrives_late_stops_the_next_step() {
    let license = FakeLicense::saying(UpdateGate::Unknown);
    let state = UpdateState::with_license(license.clone());
    check(&state, "0.70.0").await;
    license.now_says(held(HoldReason::AwaitingChoice));
    assert_eq!(
        offer_to_download(&state).await.expect_err("not downloaded"),
        UpdateDownloadError::HeldByLicense
    );

    downloaded(&state, PathBuf::from("/nonexistent"));
    assert_eq!(
        staged_to_install(&state).await.expect_err("not installed"),
        UpdateInstallError::HeldByLicense
    );
    assert!(license.installed_unasked().is_empty());
}

/// Windows and Linux: the installer waits for Restart, so the license still has the last word.
#[tokio::test]
async fn a_staged_installer_goes_when_the_license_stops_including_it() {
    let dir = crate::test_support::TestDir::new("license_withdraws");
    for at_exit in [false, true] {
        let license = FakeLicense::saying(UpdateGate::PersonalUse);
        let state = UpdateState::with_license(license.clone());
        let file = dir.join("Cmdr-0.70.0-setup.exe");
        std::fs::write(&file, b"installer").expect("write");
        downloaded(&state, file.clone());
        handoff::stage(&state, "0.69.0", |_| async { None })
            .await
            .expect("staged");

        license.now_says(held(HoldReason::StayingOnVersion));
        let capture = crate::security_log::testing::capture_events();
        if at_exit {
            handoff::note_handoff_of(&state, &forcing(&[]));
        } else {
            let outcome = check(&state, "0.70.0").await;
            assert!(
                matches!(
                    outcome,
                    UpdateCheckOutcome::HeldByLicense {
                        staged_withdrawn: true,
                        ..
                    }
                ),
                "{outcome:?}"
            );
        }

        assert!(state.slots().staged_installer.is_none());
        assert!(!file.exists());
        assert!(
            capture.events().is_empty(),
            "no policy refused it, and nothing was installed"
        );
    }
}

/// An update nobody could vouch for is remembered as Cmdr's own doing; one that's included, or that
/// the person agreed to, isn't.
#[tokio::test]
async fn only_an_update_nobody_could_vouch_for_is_noted_as_unasked() {
    for (gate, noted) in [
        (UpdateGate::Unknown, vec!["0.70.0".to_string()]),
        (UpdateGate::Included, vec![]),
        (UpdateGate::PersonalUse, vec![]),
    ] {
        // Off macOS it counts at the hand-off.
        let license = FakeLicense::saying(gate);
        let state = UpdateState::with_license(license.clone());
        downloaded(&state, PathBuf::from("/nonexistent"));
        handoff::stage(&state, "0.69.0", |_| async { None })
            .await
            .expect("staged");
        assert!(
            license.installed_unasked().is_empty(),
            "a quit without Restart installs nothing"
        );
        handoff::note_handoff_of(&state, &forcing(&[]));
        assert_eq!(license.installed_unasked(), noted, "{gate:?}");

        // On macOS once it's in the bundle.
        let license = FakeLicense::saying(gate);
        let state = UpdateState::with_license(license.clone());
        note_installed_into_bundle(&state, update());
        assert_eq!(license.installed_unasked(), noted, "{gate:?}");
        assert_eq!(
            state.installed_for_next_launch(),
            Some((Version::new(0, 70, 0), Some(PUBLISHED_UNIX)))
        );
    }
}
