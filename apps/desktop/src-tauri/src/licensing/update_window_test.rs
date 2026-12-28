use super::*;
use serde_json::json;

fn day(raw: &str) -> UtcDay {
    UtcDay::parse(raw).expect("a test day")
}

fn until(raw: &str) -> UpdateWindow {
    UpdateWindow::Until { last_day: day(raw) }
}

fn record(window: UpdateWindow) -> UpdateRecord {
    UpdateRecord {
        window,
        ..UpdateRecord::default()
    }
}

const LAST_DAY: &str = "2027-10-21";

/// `null` is forever, a missing field is unknown, and so is anything that isn't a day that exists.
#[test]
fn a_day_forever_and_unknown_stay_three_answers() {
    assert_eq!(UpdateWindow::from_answer(Some(&json!(LAST_DAY))), until(LAST_DAY));
    assert_eq!(UpdateWindow::from_answer(Some(&json!(null))), UpdateWindow::Forever);
    assert_eq!(UpdateWindow::from_answer(None), UpdateWindow::Unknown);
    for broken in [
        json!(""),
        json!("unset"),
        json!("null"),
        json!("2027-02-30"),
        json!("2027-10-21T00:00:00Z"),
        json!("21.10.2027"),
        json!("2027/10/21"),
        json!("２０２７-10-21"),
        json!(20271021),
        json!(false),
        json!([]),
        json!({}),
    ] {
        assert_eq!(
            UpdateWindow::from_answer(Some(&broken)),
            UpdateWindow::Unknown,
            "{broken}"
        );
    }
}

/// What `license.json` and the windows hold.
#[test]
fn the_three_answers_survive_being_stored() {
    for (window, stored) in [
        (until(LAST_DAY), json!({ "kind": "until", "lastDay": LAST_DAY })),
        (UpdateWindow::Forever, json!({ "kind": "forever" })),
        (UpdateWindow::Unknown, json!({ "kind": "unknown" })),
    ] {
        assert_eq!(serde_json::to_value(window).expect("JSON"), stored);
        assert_eq!(serde_json::from_value::<UpdateWindow>(stored).expect("reads"), window);
    }
    // A record from before a field existed reads, with that field unknown.
    assert_eq!(
        serde_json::from_value::<UpdateRecord>(json!({})).expect("reads"),
        UpdateRecord::default()
    );
}

/// The window's last day counts whole, in UTC.
#[test]
fn a_release_belongs_to_its_utc_day() {
    for (seconds, expected) in [
        (1_824_163_199, "2027-10-21"), // 23:59:59
        (1_824_163_200, "2027-10-22"), // 00:00:00
        (-1, "1969-12-31"),
    ] {
        assert_eq!(UtcDay::of_unix(seconds), Some(day(expected)));
    }
    assert_eq!(UtcDay::of_unix(i64::MAX), None);
    let record = record(until(LAST_DAY));
    assert!(record.covers("0.70.0", UtcDay::of_unix(1_824_163_199)));
    assert!(!record.covers("0.70.0", UtcDay::of_unix(1_824_163_200)));
}

#[test]
fn what_is_not_known_takes_nothing_away() {
    for (window, released) in [
        (UpdateWindow::Unknown, Some(day("2099-01-01"))),
        (UpdateWindow::Unknown, None),
        (until(LAST_DAY), None),
    ] {
        assert!(record(window).covers("0.70.0", released), "{window:?} {released:?}");
        assert_eq!(record(window).gate("0.70.0", released, true), UpdateGate::Unknown);
    }
    for released in [Some(day("2099-01-01")), None] {
        assert!(record(UpdateWindow::Forever).covers("0.70.0", released));
        assert_eq!(
            record(UpdateWindow::Forever).gate("0.70.0", released, true),
            UpdateGate::Included
        );
    }
}

#[test]
fn an_update_from_after_the_window_waits_for_the_persons_choice() {
    let mut record = record(until(LAST_DAY));
    let after = Some(day("2027-10-22"));
    let held = |reason| UpdateGate::Held {
        reason,
        last_day: day(LAST_DAY),
    };
    assert_eq!(record.gate("0.70.0", Some(day(LAST_DAY)), true), UpdateGate::Included);
    assert_eq!(record.gate("0.70.0", after, true), held(HoldReason::AwaitingChoice));

    record.choice = Some(UpdateChoice::PersonalUse);
    assert_eq!(record.gate("0.70.0", after, true), UpdateGate::PersonalUse);

    record.choice = Some(UpdateChoice::StayOnVersion);
    assert_eq!(record.gate("0.70.0", after, true), held(HoldReason::StayingOnVersion));
    assert_eq!(
        record.gate("0.70.0", Some(day(LAST_DAY)), true),
        UpdateGate::Included,
        "paid for, whatever they chose about the others"
    );
    assert_eq!(
        record.gate("0.70.0", None, true),
        held(HoldReason::StayingOnVersion),
        "they said no updates, so one nobody can date waits too"
    );
}

/// Someone who installed a newer version by hand already runs it as Personal: another update takes
/// nothing more, so there's nothing to ask. They can still say "no updates".
#[test]
fn a_version_the_license_never_covered_updates_like_any_personal_install() {
    let mut record = record(until(LAST_DAY));
    let after = Some(day("2027-12-01"));
    assert_eq!(record.gate("0.70.0", after, false), UpdateGate::PersonalUse);
    assert_eq!(
        record.gate("0.70.0", None, false),
        UpdateGate::PersonalUse,
        "not unknown, which would give the next version a license this one doesn't have"
    );

    record.choice = Some(UpdateChoice::StayOnVersion);
    assert!(matches!(record.gate("0.70.0", after, false), UpdateGate::Held { .. }));
}

/// Cmdr installed it by itself while the window was unknown, so nobody agreed to losing the license.
#[test]
fn a_version_installed_without_asking_keeps_the_license() {
    let mut record = UpdateRecord {
        installed_unasked: Some("0.70.0".into()),
        ..UpdateRecord::default()
    };
    assert!(record.learn(until(LAST_DAY)));
    let after = Some(day("2027-12-01"));
    assert!(record.covers("0.70.0", after));
    assert!(!record.covers("0.71.0", after), "only that one");
    assert_eq!(
        record.gate("0.70.0", after, true),
        UpdateGate::Included,
        "it waits for the restart, so there's nothing left to ask about it"
    );
    assert!(
        matches!(record.gate("0.71.0", after, true), UpdateGate::Held { .. }),
        "the next one asks"
    );
    record.choice = Some(UpdateChoice::StayOnVersion);
    assert!(
        matches!(record.gate("0.70.0", after, true), UpdateGate::Held { .. }),
        "no updates means that one too, where it never got installed"
    );
}

/// A renewal wins over an earlier choice, with nobody clicking anything.
#[test]
fn a_later_window_lets_updates_go_on_and_forgets_the_choice() {
    for choice in [UpdateChoice::PersonalUse, UpdateChoice::StayOnVersion] {
        for (renewed, included) in [
            (until("2028-10-21"), day("2028-10-21")),
            (UpdateWindow::Forever, day("2099-01-01")),
        ] {
            let mut record = record(until(LAST_DAY));
            record.hold("0.70.0");
            record.choice = Some(choice);

            assert!(record.learn(renewed));

            assert!(record.covers("0.70.0", Some(included)));
            assert_eq!(record.gate("0.70.0", Some(included), true), UpdateGate::Included);
            assert_eq!((record.choice, record.held.clone()), (None, None));
        }
    }
}

#[test]
fn an_answer_that_does_not_say_or_says_the_same_changes_nothing() {
    for known in [until(LAST_DAY), UpdateWindow::Forever] {
        let mut record = record(known);
        record.choice = Some(UpdateChoice::StayOnVersion);
        let before = record.clone();
        assert!(!record.learn(UpdateWindow::Unknown));
        assert!(!record.learn(known));
        assert_eq!(record, before);
    }
}

#[test]
fn the_question_comes_once_per_new_version() {
    let mut record = record(until(LAST_DAY));
    assert!(record.hold("0.70.0"));
    assert!(record.hold("0.70.0"), "still not shown, so still to ask");
    record.held.as_mut().expect("held").asked = true;
    assert!(!record.hold("0.70.0"));
    assert!(record.hold("0.71.0"));
}
