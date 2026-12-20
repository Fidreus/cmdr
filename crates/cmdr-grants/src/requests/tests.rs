use super::*;
use crate::fixtures::{label, strong, weak};
use crate::places::{BroadPlaces, GrantPlaces, HomeRow};

const T0: UnixMillis = UnixMillis(1_000_000_000);

fn at(secs: u64) -> UnixMillis {
    T0.plus(Duration::from_secs(secs))
}

fn rid(n: u8) -> RequestId {
    RequestId::from_bytes([n; 16])
}

fn id(key: &AgentKey) -> AgentId {
    AgentId::of(key)
}

fn none() -> GrantLimits {
    GrantLimits::default()
}

/// A machine with `key` connected, and its first call raised as request `n`.
fn raised(machine: &mut Requests, key: &AgentKey, n: u8, now: UnixMillis) -> RaiseOutcome {
    machine.connected(key);
    machine.raise(key, label(key), rid(n), now, &none()).expect("raised")
}

fn home_allowance() -> Allowance {
    Allowance {
        places: GrantPlaces::Broad {
            places: BroadPlaces {
                home: HomeRow::On {
                    lent: Default::default(),
                },
                ..BroadPlaces::NONE
            },
        },
        contents: false,
    }
}

fn allow() -> Answer {
    Answer::Allow {
        allowance: home_allowance(),
        until: Until::Forever,
    }
}

fn weak_n(n: usize) -> AgentKey {
    weak(&format!("/opt/test/dir{n}/prog{n}"))
}

#[test]
fn the_first_call_raises_one_request_and_the_second_finds_it() {
    let mut machine = Requests::new(GrantSet::new());
    let key = strong("a");
    assert_eq!(raised(&mut machine, &key, 1, T0), RaiseOutcome::Raised(rid(1)));
    assert_eq!(
        machine.raise(&key, label(&key), rid(2), at(1), &none()),
        Ok(RaiseOutcome::AlreadyPending(rid(1))),
        "one pending per agent"
    );
    assert_eq!(machine.pending().len(), 1);
    assert_eq!(machine.pending()[0].id, rid(1));
}

#[test]
fn a_call_with_no_open_connection_raises_nothing() {
    let mut machine = Requests::new(GrantSet::new());
    let key = strong("a");
    assert_eq!(
        machine.raise(&key, label(&key), rid(1), T0, &none()),
        Err(RaiseRefused::NotConnected)
    );
    assert!(machine.pending().is_empty());
}

#[test]
fn an_agent_with_a_live_grant_or_a_denial_needs_no_request() {
    let mut machine = Requests::new(GrantSet::new());
    let (granted, denied) = (strong("granted"), strong("denied"));
    raised(&mut machine, &granted, 1, T0);
    machine.answer(rid(1), allow(), at(1), &none()).unwrap();
    raised(&mut machine, &denied, 2, at(2));
    machine.answer(rid(2), Answer::DontAllow, at(3), &none()).unwrap();
    assert_eq!(
        machine.raise(&granted, label(&granted), rid(3), at(4), &none()),
        Ok(RaiseOutcome::NotNeeded)
    );
    assert_eq!(
        machine.raise(&denied, label(&denied), rid(4), at(4), &none()),
        Ok(RaiseOutcome::NotNeeded)
    );
    assert!(machine.pending().is_empty());
}

#[test]
fn an_expired_grant_asks_again_normally() {
    let mut machine = Requests::new(GrantSet::new());
    let key = strong("a");
    raised(&mut machine, &key, 1, T0);
    machine
        .answer(
            rid(1),
            Answer::Allow {
                allowance: home_allowance(),
                until: Until::At { at: at(100) },
            },
            at(1),
            &none(),
        )
        .unwrap();
    assert_eq!(
        machine.raise(&key, label(&key), rid(2), at(99), &none()),
        Ok(RaiseOutcome::NotNeeded)
    );
    assert_eq!(
        machine.raise(&key, label(&key), rid(3), at(100), &none()),
        Ok(RaiseOutcome::Raised(rid(3)))
    );
    assert!(!machine.pending()[0].silent, "expiry asks again with the normal flow");
    let ended = machine.tick(at(100));
    assert_eq!(ended.grants, vec![id(&key)]);
    assert!(machine.set().get(id(&key)).is_none());
}

#[test]
fn three_pending_per_class_and_weak_never_takes_a_strong_slot() {
    let mut machine = Requests::new(GrantSet::new());
    for n in 0..CLASS_PENDING_CAP {
        raised(&mut machine, &weak_n(n), n as u8, T0);
    }
    let fourth = weak_n(9);
    machine.connected(&fourth);
    assert_eq!(
        machine.raise(&fourth, label(&fourth), rid(90), T0, &none()),
        Err(RaiseRefused::ClassFull)
    );
    // A strong agent still gets its own slot.
    let key = strong("real");
    assert_eq!(raised(&mut machine, &key, 91, T0), RaiseOutcome::Raised(rid(91)));
    // And strong requests fill their own three without touching weak's.
    raised(&mut machine, &strong("s2"), 92, T0);
    raised(&mut machine, &strong("s3"), 93, T0);
    let s4 = strong("s4");
    machine.connected(&s4);
    assert_eq!(
        machine.raise(&s4, label(&s4), rid(94), T0, &none()),
        Err(RaiseRefused::ClassFull)
    );
}

#[test]
fn a_full_class_frees_a_slot_when_a_request_is_answered() {
    let mut machine = Requests::new(GrantSet::new());
    for n in 0..CLASS_PENDING_CAP {
        raised(&mut machine, &weak_n(n), n as u8, T0);
    }
    machine.answer(rid(0), Answer::DontAllow, at(1), &none()).unwrap();
    let next = weak("/opt/test/other-folder/agent");
    assert_eq!(raised(&mut machine, &next, 50, at(2)), RaiseOutcome::Raised(rid(50)));
}

#[test]
fn a_request_ends_sixty_seconds_after_the_last_connection_closes() {
    let mut machine = Requests::new(GrantSet::new());
    let key = strong("a");
    raised(&mut machine, &key, 1, T0);
    machine.connected(&key); // a second connection
    machine.disconnected(&key, at(10));
    assert_eq!(machine.pending()[0].ends_at, None, "one connection is still open");
    machine.disconnected(&key, at(20));
    assert_eq!(machine.pending()[0].ends_at, Some(at(80)));
    assert!(machine.tick(at(79)).requests.is_empty());
    assert_eq!(machine.pending().len(), 1);
    assert_eq!(machine.tick(at(80)).requests, vec![rid(1)], "it ends at its instant");
    assert!(machine.pending().is_empty());
    assert!(machine.set().records().is_empty(), "unrecorded");
}

#[test]
fn reconnecting_inside_the_grace_keeps_the_request() {
    let mut machine = Requests::new(GrantSet::new());
    let key = strong("a");
    raised(&mut machine, &key, 1, T0);
    machine.disconnected(&key, at(10));
    machine.connected(&key);
    assert_eq!(machine.pending()[0].ends_at, None);
    assert!(machine.tick(at(500)).requests.is_empty());
}

#[test]
fn a_dead_connections_request_cannot_be_answered() {
    let mut machine = Requests::new(GrantSet::new());
    let key = strong("a");
    raised(&mut machine, &key, 1, T0);
    machine.disconnected(&key, at(1));
    machine.tick(at(61));
    assert_eq!(
        machine.answer(rid(1), allow(), at(62), &none()),
        Err(AnswerRefused::NotOpen)
    );
}

#[test]
fn the_requests_bounds_are_the_plans_numbers() {
    assert_eq!(
        (
            CLASS_PENDING_CAP,
            DISCONNECT_GRACE,
            AUTO_OPEN_GAP,
            AUTO_OPEN_PER_HOUR,
            WEAK_PAUSE
        ),
        (
            3,
            Duration::from_secs(60),
            Duration::from_secs(600),
            3,
            Duration::from_secs(86_400)
        )
    );
}

#[test]
fn the_auto_open_budget_is_one_per_ten_minutes_and_three_per_hour_per_class() {
    let mut machine = Requests::new(GrantSet::new());
    let keys: Vec<_> = (0..4).map(|n| strong(&format!("s{n}"))).collect();
    // The strong class's pending cap is 3, so answer between rounds.
    raised(&mut machine, &keys[0], 1, T0);
    assert_eq!(machine.announce(rid(1), T0), Ok(()));
    machine.answer(rid(1), Answer::DontAllow, at(1), &none()).unwrap();
    raised(&mut machine, &keys[1], 2, at(2));
    assert_eq!(
        machine.announce(rid(2), at(2)),
        Err(AnnounceRefused::Budget { retry_at: at(600) }),
        "one per ten minutes"
    );
    assert_eq!(machine.next_announceable(at(2)), None);
    assert_eq!(machine.next_announceable(at(600)), Some(rid(2)));
    assert_eq!(machine.announce(rid(2), at(600)), Ok(()));
    machine.answer(rid(2), Answer::DontAllow, at(601), &none()).unwrap();
    raised(&mut machine, &keys[2], 3, at(602));
    assert_eq!(machine.announce(rid(3), at(1200)), Ok(()), "the third in the hour");
    machine.answer(rid(3), Answer::DontAllow, at(1201), &none()).unwrap();
    raised(&mut machine, &keys[3], 4, at(1202));
    assert_eq!(
        machine.announce(rid(4), at(1800)),
        Err(AnnounceRefused::Budget { retry_at: at(3600) }),
        "three an hour: the next slot frees when the first leaves the hour"
    );
    assert_eq!(machine.announce(rid(4), at(3600)), Ok(()));
}

#[test]
fn the_classes_budgets_are_separate() {
    let mut machine = Requests::new(GrantSet::new());
    raised(&mut machine, &weak_n(0), 1, T0);
    raised(&mut machine, &strong("a"), 2, T0);
    assert_eq!(machine.announce(rid(1), T0), Ok(()));
    assert_eq!(
        machine.announce(rid(2), T0),
        Ok(()),
        "a weak announcement never spends strong's slot"
    );
}

#[test]
fn announcing_a_request_twice_costs_one_slot() {
    let mut machine = Requests::new(GrantSet::new());
    raised(&mut machine, &strong("a"), 1, T0);
    machine.announce(rid(1), T0).unwrap();
    assert_eq!(
        machine.announce(rid(1), at(5)),
        Ok(()),
        "the same request opens again for free"
    );
    raised(&mut machine, &strong("b"), 2, at(6));
    assert!(
        matches!(machine.announce(rid(2), at(6)), Err(AnnounceRefused::Budget { .. })),
        "only one slot was spent"
    );
}

#[test]
fn two_weak_denials_within_an_hour_pause_weak_announcements_for_a_day_and_not_strong_ones() {
    let mut machine = Requests::new(GrantSet::new());
    raised(&mut machine, &weak_n(0), 1, T0);
    machine.answer(rid(1), Answer::DontAllow, at(10), &none()).unwrap();
    raised(&mut machine, &weak("/opt/test/elsewhere/other"), 2, at(20));
    assert_eq!(machine.announce(rid(2), at(20)), Ok(()), "one denial doesn't pause");
    machine.answer(rid(2), Answer::DontAllow, at(30), &none()).unwrap();
    let third = weak("/opt/test/third/agent");
    raised(&mut machine, &third, 3, at(40));
    let until = at(30).plus(WEAK_PAUSE);
    assert_eq!(machine.announce(rid(3), at(40)), Err(AnnounceRefused::Paused { until }));
    assert_eq!(machine.next_announceable(at(40)), None);
    assert!(
        matches!(machine.announce(rid(3), until), Ok(())),
        "the pause ends at its instant"
    );
    // The request still waits, answerable from Settings, throughout.
    assert_eq!(machine.pending().len(), 1);
    // Strong keeps the approved flow inside its own budget.
    raised(&mut machine, &strong("a"), 4, at(50));
    assert_eq!(machine.announce(rid(4), at(50)), Ok(()));
}

#[test]
fn two_weak_denials_more_than_an_hour_apart_dont_pause() {
    let mut machine = Requests::new(GrantSet::new());
    raised(&mut machine, &weak_n(0), 1, T0);
    machine.answer(rid(1), Answer::DontAllow, at(10), &none()).unwrap();
    raised(&mut machine, &weak("/opt/test/elsewhere/other"), 2, at(3_700));
    machine.answer(rid(2), Answer::DontAllow, at(3_710), &none()).unwrap();
    raised(&mut machine, &weak("/opt/test/third/agent"), 3, at(3_720));
    assert_eq!(machine.announce(rid(3), at(3_720)), Ok(()));
}

#[test]
fn a_removed_agents_next_request_waits_silently() {
    let mut machine = Requests::new(GrantSet::new());
    let key = strong("a");
    raised(&mut machine, &key, 1, T0);
    machine.answer(rid(1), allow(), at(1), &none()).unwrap();
    assert!(machine.remove_grant(id(&key), at(5)));
    assert!(matches!(machine.set().get(id(&key)), Some(AgentRecord::Removed { .. })));
    assert_eq!(
        machine.raise(&key, label(&key), rid(2), at(6), &none()),
        Ok(RaiseOutcome::Raised(rid(2)))
    );
    assert!(machine.pending()[0].silent);
    assert_eq!(machine.announce(rid(2), at(6)), Err(AnnounceRefused::Silent));
    assert_eq!(machine.next_announceable(at(6)), None);
    // A person can still answer it from Settings, and Removed ends there.
    machine.answer(rid(2), allow(), at(7), &none()).unwrap();
    assert!(matches!(machine.set().get(id(&key)), Some(AgentRecord::Allowed(_))));
}

#[test]
fn removing_a_grant_when_the_denial_slots_are_full_still_removes_it() {
    let mut machine = Requests::new(GrantSet::new());
    let key = strong("a");
    raised(&mut machine, &key, 1, T0);
    machine.answer(rid(1), allow(), at(1), &none()).unwrap();
    let mut set = machine.set().clone();
    for n in 0..crate::grant::MAX_DENIALS {
        set.insert(crate::fixtures::not_allowed(&strong(&format!("d{n}"))))
            .unwrap();
    }
    let mut machine = Requests::new(set);
    assert!(machine.remove_grant(id(&key), at(5)));
    assert!(machine.set().get(id(&key)).is_none(), "a person's Remove always works");
}

#[test]
fn removing_what_isnt_a_grant_does_nothing() {
    let mut machine = Requests::new(GrantSet::new());
    assert!(!machine.remove_grant(id(&strong("nobody")), T0));
}

#[test]
fn dont_allow_sticks_until_ask_again_and_covers_a_weak_agents_copies() {
    let mut machine = Requests::new(GrantSet::new());
    let original = weak("/opt/test/tools/agent-x");
    raised(&mut machine, &original, 1, T0);
    machine.answer(rid(1), Answer::DontAllow, at(1), &none()).unwrap();
    let copy = weak("/Users/test_user_1/Downloads/agent-x");
    machine.connected(&copy);
    assert_eq!(
        machine.raise(&copy, label(&copy), rid(2), at(2), &none()),
        Ok(RaiseOutcome::NotNeeded)
    );
    assert!(machine.ask_again(id(&original)));
    assert_eq!(
        machine.raise(&copy, label(&copy), rid(3), at(3), &none()),
        Ok(RaiseOutcome::Raised(rid(3)))
    );
    assert!(!machine.ask_again(id(&strong("nobody"))));
}

#[test]
fn the_allow_choice_is_cut_to_policy_and_the_key_comes_from_the_request() {
    let mut machine = Requests::new(GrantSet::new());
    let key = strong("a");
    raised(&mut machine, &key, 1, T0);
    let limits = GrantLimits {
        contents_disabled: true,
        ..GrantLimits::default()
    };
    let wide = Answer::Allow {
        allowance: Allowance {
            contents: true,
            ..home_allowance()
        },
        until: Until::Forever,
    };
    machine.answer(rid(1), wide, at(1), &limits).unwrap();
    let Some(AgentRecord::Allowed(grant)) = machine.set().get(id(&key)) else {
        panic!("allowed")
    };
    assert!(!grant.allowance.contents, "policy cut contents");
    assert_eq!(grant.key, key);
    assert_eq!((grant.made, grant.changed), (at(1), at(1)));
}

#[test]
fn nothing_is_granted_or_asked_while_policy_forbids_grants() {
    let mut machine = Requests::new(GrantSet::new());
    let key = strong("a");
    let off = GrantLimits {
        grants_disabled: true,
        ..GrantLimits::default()
    };
    machine.connected(&key);
    assert_eq!(
        machine.raise(&key, label(&key), rid(1), T0, &off),
        Err(RaiseRefused::GrantsOff)
    );
    raised(&mut machine, &key, 2, T0);
    assert_eq!(
        machine.answer(rid(2), allow(), at(1), &off),
        Err(AnswerRefused::GrantsOff)
    );
    assert_eq!(machine.pending().len(), 1, "the request still waits");
}

#[test]
fn the_65th_allow_is_refused_and_the_request_stays_open() {
    let mut set = GrantSet::new();
    for n in 0..crate::grant::MAX_ALLOWED {
        set.insert(crate::fixtures::allowed(&strong(&format!("agent{n}"))))
            .unwrap();
    }
    let mut machine = Requests::new(set);
    let key = strong("one-more");
    raised(&mut machine, &key, 1, T0);
    let before = machine.clone();
    assert_eq!(
        machine.answer(rid(1), allow(), at(1), &none()),
        Err(AnswerRefused::AllowedFull)
    );
    assert_eq!(machine, before, "a refused answer changes nothing");
    machine.answer(rid(1), Answer::DontAllow, at(2), &none()).unwrap();
}

#[test]
fn a_class_with_full_denial_slots_raises_no_new_request() {
    let mut set = GrantSet::new();
    for n in 0..crate::grant::MAX_WEAK_DENIALS {
        set.insert(crate::fixtures::not_allowed(&weak_n(1000 + n))).unwrap();
    }
    let mut machine = Requests::new(set);
    let newcomer = weak("/opt/test/brand-new/agent");
    machine.connected(&newcomer);
    assert_eq!(
        machine.raise(&newcomer, label(&newcomer), rid(1), T0, &none()),
        Err(RaiseRefused::RecordsFull)
    );
    // Strong still can: weak denials never take its slots.
    assert_eq!(
        raised(&mut machine, &strong("real"), 2, T0),
        RaiseOutcome::Raised(rid(2))
    );
    // And the allowed cap is separate from the denial cap: nothing evicted.
    assert_eq!(machine.set().denial_counts().0, crate::grant::MAX_WEAK_DENIALS);
}

#[test]
fn a_denial_answer_with_the_slots_full_is_refused_not_evicting() {
    let mut machine = Requests::new(GrantSet::new());
    let key = weak("/opt/test/late/agent");
    raised(&mut machine, &key, 1, T0);
    let mut set = machine.set().clone();
    for n in 0..crate::grant::MAX_WEAK_DENIALS {
        set.insert(crate::fixtures::not_allowed(&weak_n(2000 + n))).unwrap();
    }
    let mut full = Requests { set, ..machine };
    let before = full.clone();
    assert_eq!(
        full.answer(rid(1), Answer::DontAllow, at(1), &none()),
        Err(AnswerRefused::DenialsFull)
    );
    assert_eq!(full, before);
    full.clear_denials();
    assert!(full.answer(rid(1), Answer::DontAllow, at(2), &none()).is_ok());
}

#[test]
fn a_repeated_call_updates_the_label_the_dialog_shows() {
    let mut machine = Requests::new(GrantSet::new());
    let key = weak("/opt/test/tools/agent-x");
    raised(&mut machine, &key, 1, T0);
    let mut newer = label(&key);
    newer.client_name = crate::identity::ClientName::new("Agent X 2");
    machine.raise(&key, newer.clone(), rid(2), at(1), &none()).unwrap();
    assert_eq!(machine.pending()[0].label, newer);
    assert_eq!(machine.pending()[0].id, rid(1), "the id stays");
}

#[test]
fn request_ids_round_trip_as_text() {
    let id = rid(0xab);
    assert_eq!(id.to_string(), "ab".repeat(16));
    assert_eq!(id.to_string().parse::<RequestId>(), Ok(id));
    assert!("nope".parse::<RequestId>().is_err());
    assert_eq!(
        serde_json::from_str::<RequestId>(&serde_json::to_string(&id).unwrap()).unwrap(),
        id
    );
}
