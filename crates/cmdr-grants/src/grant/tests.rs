use super::*;
use crate::fixtures::{allowed, not_allowed, removed, strong, weak};

fn id(key: &AgentKey) -> AgentId {
    AgentId::of(key)
}

#[test]
fn a_set_round_trips_and_keeps_every_state() {
    let mut set = GrantSet::new();
    set.insert(allowed(&strong("a"))).unwrap();
    set.insert(not_allowed(&weak("/opt/test/b"))).unwrap();
    set.insert(removed(&weak("/opt/test/c"))).unwrap();
    let json = serde_json::to_string(&set).unwrap();
    assert_eq!(serde_json::from_str::<GrantSet>(&json).unwrap(), set);
}

#[test]
fn a_newer_version_is_refused_whole() {
    let json = r#"{"version":2,"records":[]}"#;
    assert!(serde_json::from_str::<GrantSet>(json).is_err());
    assert_eq!(
        GrantSet::from_records(2, vec![]),
        Err(GrantSetError::UnsupportedVersion(2))
    );
    assert_eq!(
        GrantSet::from_records(0, vec![]),
        Err(GrantSetError::UnsupportedVersion(0))
    );
}

#[test]
fn a_stored_set_with_two_records_for_one_agent_fails_to_load_but_an_insert_replaces() {
    let key = strong("a");
    assert_eq!(
        GrantSet::from_records(STORE_VERSION, vec![allowed(&key), not_allowed(&key)]),
        Err(GrantSetError::DuplicateAgent)
    );
    let mut set = GrantSet::new();
    set.insert(allowed(&key)).unwrap();
    assert_eq!(set.insert(removed(&key)), Ok(Some(allowed(&key))));
    assert_eq!(set.records().len(), 1);
}

#[test]
fn the_caps_are_the_plans_numbers() {
    assert_eq!((MAX_ALLOWED, MAX_DENIALS, MAX_WEAK_DENIALS), (64, 256, 192));
}

#[test]
fn the_65th_allowed_is_refused_and_no_record_is_evicted() {
    let mut set = GrantSet::new();
    for n in 0..MAX_ALLOWED {
        set.insert(allowed(&strong(&format!("agent{n}")))).unwrap();
    }
    let before = set.clone();
    assert_eq!(
        set.insert(allowed(&strong("one-too-many"))),
        Err(InsertRefused::AllowedFull)
    );
    assert_eq!(set, before);
    // Replacing an existing allowed grant is not growth.
    assert!(set.insert(allowed(&strong("agent0"))).is_ok());
    // Turning one into a denial frees an allowed slot.
    set.insert(not_allowed(&strong("agent1"))).unwrap();
    assert!(set.insert(allowed(&strong("one-too-many"))).is_ok());
}

#[test]
fn the_257th_denial_is_refused_and_no_record_is_evicted() {
    let mut set = GrantSet::new();
    for n in 0..MAX_WEAK_DENIALS {
        let key = weak(&format!("/opt/test/{n}/x"));
        set.insert(if n % 2 == 0 { not_allowed(&key) } else { removed(&key) })
            .unwrap();
    }
    for n in 0..(MAX_DENIALS - MAX_WEAK_DENIALS) {
        set.insert(not_allowed(&strong(&format!("s{n}")))).unwrap();
    }
    let before = set.clone();
    assert_eq!(
        set.insert(not_allowed(&strong("one-too-many"))),
        Err(InsertRefused::DenialsFull)
    );
    assert_eq!(
        set.insert(removed(&weak("/opt/test/one-too-many/x"))),
        Err(InsertRefused::DenialsFull)
    );
    assert_eq!(set, before);
    // The allowed cap is separate: denials never crowd a real grant.
    assert!(set.insert(allowed(&strong("a-real-grant"))).is_ok());
}

#[test]
fn weak_denials_never_take_the_slots_a_strong_agent_needs() {
    let mut set = GrantSet::new();
    for n in 0..MAX_WEAK_DENIALS {
        set.insert(not_allowed(&weak(&format!("/opt/test/{n}/x")))).unwrap();
    }
    assert_eq!(
        set.insert(not_allowed(&weak("/opt/test/more/x"))),
        Err(InsertRefused::DenialsFull)
    );
    assert!(!set.has_denial_room(IdentityClass::Weak));
    assert!(set.has_denial_room(IdentityClass::Strong));
    set.insert(not_allowed(&strong("real"))).unwrap();
}

#[test]
fn a_stored_set_past_a_cap_fails_to_load() {
    let too_many_allowed: Vec<_> = (0..=MAX_ALLOWED).map(|n| allowed(&strong(&format!("a{n}")))).collect();
    assert_eq!(
        GrantSet::from_records(STORE_VERSION, too_many_allowed),
        Err(GrantSetError::TooManyAllowed)
    );
    let too_many_denials: Vec<_> = (0..=MAX_DENIALS)
        .map(|n| not_allowed(&strong(&format!("d{n}"))))
        .collect();
    assert_eq!(
        GrantSet::from_records(STORE_VERSION, too_many_denials),
        Err(GrantSetError::TooManyDenials)
    );
}

#[test]
fn clearing_denials_keeps_every_grant() {
    let mut set = GrantSet::new();
    set.insert(allowed(&strong("a"))).unwrap();
    set.insert(not_allowed(&strong("b"))).unwrap();
    set.insert(removed(&strong("c"))).unwrap();
    set.clear_denials();
    assert_eq!(set.records().len(), 1);
    assert!(set.get(id(&strong("a"))).is_some());
}

mod standing {
    use super::*;
    use crate::fixtures::grant;
    use crate::places::{Allowance, BroadPlaces, GrantPlaces, HomeRow};

    const NOW: UnixMillis = UnixMillis(1_000_000);

    fn standing(set: &GrantSet, key: &AgentKey) -> Standing {
        set.standing(key, NOW, &GrantLimits::default())
    }

    #[test]
    fn a_stranger_is_ungranted_a_grant_is_granted_a_denial_is_not_allowed() {
        let mut set = GrantSet::new();
        set.insert(allowed(&strong("a"))).unwrap();
        set.insert(not_allowed(&strong("b"))).unwrap();
        set.insert(removed(&strong("c"))).unwrap();
        assert_eq!(standing(&set, &strong("a")), Standing::Granted { contents: true });
        assert_eq!(standing(&set, &strong("b")), Standing::NotAllowed);
        assert_eq!(standing(&set, &strong("c")), Standing::Ungranted);
        assert_eq!(standing(&set, &strong("nobody")), Standing::Ungranted);
    }

    #[test]
    fn a_grant_stops_at_its_instant() {
        let key = strong("a");
        let mut set = GrantSet::new();
        set.insert(AgentRecord::Allowed(grant(
            &key,
            Until::At {
                at: UnixMillis(NOW.0 + 1),
            },
        )))
        .unwrap();
        assert_eq!(standing(&set, &key), Standing::Granted { contents: true });
        assert_eq!(
            set.standing(&key, UnixMillis(NOW.0 + 1), &GrantLimits::default()),
            Standing::Ungranted
        );
        assert_eq!(
            set.standing(&key, UnixMillis(NOW.0 + 2), &GrantLimits::default()),
            Standing::Ungranted
        );
    }

    #[test]
    fn expiring_removes_exactly_the_ended_grants() {
        let (ends, stays) = (strong("ends"), strong("stays"));
        let mut set = GrantSet::new();
        set.insert(AgentRecord::Allowed(grant(&ends, Until::At { at: NOW })))
            .unwrap();
        set.insert(allowed(&stays)).unwrap();
        set.insert(not_allowed(&strong("denied"))).unwrap();
        assert_eq!(set.expire(UnixMillis(NOW.0 - 1)), vec![]);
        assert_eq!(set.expire(NOW), vec![id(&ends)]);
        assert!(set.get(id(&ends)).is_none());
        assert!(set.get(id(&stays)).is_some());
        assert_eq!(set.records().len(), 2, "a denial never expires");
    }

    #[test]
    fn policy_that_forbids_grants_makes_everything_ungranted_and_leaves_the_records() {
        let mut set = GrantSet::new();
        set.insert(allowed(&strong("a"))).unwrap();
        set.insert(not_allowed(&strong("b"))).unwrap();
        let off = GrantLimits {
            grants_disabled: true,
            ..GrantLimits::default()
        };
        assert_eq!(set.standing(&strong("a"), NOW, &off), Standing::Ungranted);
        assert_eq!(set.standing(&strong("b"), NOW, &off), Standing::Ungranted);
        assert_eq!(set.records().len(), 2, "stored grants stay dormant");
    }

    #[test]
    fn a_live_grants_contents_are_cut_to_policy_at_use() {
        let mut set = GrantSet::new();
        set.insert(allowed(&strong("a"))).unwrap();
        let limits = GrantLimits {
            contents_disabled: true,
            ..GrantLimits::default()
        };
        assert_eq!(
            set.standing(&strong("a"), NOW, &limits),
            Standing::Granted { contents: false }
        );
    }

    #[test]
    fn a_grant_without_contents_says_so() {
        let key = strong("a");
        let mut one = grant(&key, Until::Forever);
        one.allowance = Allowance {
            places: GrantPlaces::Broad {
                places: BroadPlaces {
                    home: HomeRow::On {
                        lent: Default::default(),
                    },
                    ..BroadPlaces::NONE
                },
            },
            contents: false,
        };
        let mut set = GrantSet::new();
        set.insert(AgentRecord::Allowed(one)).unwrap();
        assert_eq!(standing(&set, &key), Standing::Granted { contents: false });
    }

    #[test]
    fn a_weak_denial_covers_a_copy_with_the_same_file_name_or_the_same_folder_and_nothing_else() {
        let mut set = GrantSet::new();
        set.insert(not_allowed(&weak("/opt/test/tools/agent-x"))).unwrap();
        // The same file name elsewhere (a re-download), in another case.
        assert_eq!(
            standing(&set, &weak("/Users/test_user_1/Downloads/AGENT-X")),
            Standing::NotAllowed
        );
        // A different file in the same folder (a copied and renamed binary).
        assert_eq!(standing(&set, &weak("/opt/test/tools/renamed")), Standing::NotAllowed);
        // The same folder, spelled in another case.
        assert_eq!(standing(&set, &weak("/OPT/test/Tools/other")), Standing::NotAllowed);
        // An unrelated weak key.
        assert_eq!(standing(&set, &weak("/opt/test/elsewhere/other")), Standing::Ungranted);
        // A sibling-prefix folder is another folder.
        assert_eq!(standing(&set, &weak("/opt/test/tools2/other")), Standing::Ungranted);
        // A strong agent is never covered by a weak one's denial.
        assert_eq!(standing(&set, &strong("agent-x")), Standing::Ungranted);
    }

    #[test]
    fn a_strong_denial_covers_no_copies() {
        let mut set = GrantSet::new();
        set.insert(not_allowed(&strong("a"))).unwrap();
        assert_eq!(standing(&set, &weak("/opt/test/a")), Standing::Ungranted);
    }

    #[test]
    fn a_weak_agent_with_its_own_grant_isnt_covered_by_another_denial() {
        let mut set = GrantSet::new();
        set.insert(not_allowed(&weak("/opt/test/tools/agent-x"))).unwrap();
        set.insert(allowed(&weak("/opt/test/tools/agent-y"))).unwrap();
        assert_eq!(
            standing(&set, &weak("/opt/test/tools/agent-y")),
            Standing::Granted { contents: true }
        );
    }
}
