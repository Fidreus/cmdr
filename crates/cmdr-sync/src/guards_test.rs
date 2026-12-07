//! The plan's guards: each refusal and each warning, and when they stay quiet.

use crate::classify::classify;
use crate::guards::{GuardLimits, GuardOutcome, GuardRefusal, SideFacts, SyncRoute, SyncWarning, check};
use crate::model::{CompareOptions, NameFilter, PlanAction, SyncMode, SyncPairs, SyncSide, SyncTree};
use crate::plan::{ModeDeviation, plan, set_action};
use crate::test_trees::{d, f, locked, row_at, tree, unreadable_root};

const PLAIN: SideFacts = SideFacts {
    read_only: false,
    has_trash: true,
    dates_are_upload_times: false,
    route: None,
    overlaps_other_root: false,
};

fn planned(left: &SyncTree, right: &SyncTree, mode: SyncMode) -> SyncPairs {
    let mut pairs = classify(left, right, &CompareOptions::default());
    plan(&mut pairs, mode);
    pairs
}

fn guard(
    left: &SyncTree,
    right: &SyncTree,
    mode: SyncMode,
    left_facts: SideFacts,
    right_facts: SideFacts,
) -> GuardOutcome {
    let pairs = planned(left, right, mode);
    check(
        &pairs,
        left,
        right,
        mode,
        left_facts,
        right_facts,
        GuardLimits::default(),
    )
}

#[test]
fn a_plan_that_deletes_more_than_the_limit_is_refused() {
    let left = tree(vec![f("a", 1, 1)]);
    let right = tree(vec![f("a", 1, 1), f("b", 1, 1), d("c", vec![f("d", 1, 1)])]);

    let outcome = guard(&left, &right, SyncMode::MirrorRight, PLAIN, PLAIN);

    assert_eq!(
        outcome.refusals,
        [GuardRefusal::TooManyRemovals {
            side: SyncSide::Right,
            removing: 3,
            total: 4,
            limit_percent: 50,
        }]
    );
    let pairs = planned(&left, &right, SyncMode::MirrorRight);
    let off = GuardLimits {
        max_removal_percent: 100,
    };
    assert!(
        check(&pairs, &left, &right, SyncMode::MirrorRight, PLAIN, PLAIN, off)
            .refusals
            .is_empty()
    );
    let at_limit = GuardLimits {
        max_removal_percent: 75,
    };
    assert!(
        check(&pairs, &left, &right, SyncMode::MirrorRight, PLAIN, PLAIN, at_limit)
            .refusals
            .is_empty()
    );
}

// Regression: the limit once counted the target's whole walked tree, so a filter
// that matched nothing on the left let a mirror delete every matching file on the
// right while staying under the limit (4 of 10 entries is 40 %).
#[test]
fn the_removal_limit_counts_only_what_the_filter_compares() {
    let left = tree(vec![f("keep.txt", 1, 1)]);
    let right = tree(vec![
        f("a.jpg", 1, 1),
        f("b.jpg", 1, 1),
        f("c.jpg", 1, 1),
        f("d.jpg", 1, 1),
        f("e.txt", 1, 1),
        f("f.txt", 1, 1),
        f("g.txt", 1, 1),
        f("h.txt", 1, 1),
        f("i.txt", 1, 1),
        f("keep.txt", 1, 1),
    ]);
    let options = CompareOptions {
        filter: NameFilter {
            include: vec!["*.jpg".to_owned()],
            exclude: Vec::new(),
        },
        ..CompareOptions::default()
    };
    let mut pairs = classify(&left, &right, &options);
    plan(&mut pairs, SyncMode::MirrorRight);

    let outcome = check(
        &pairs,
        &left,
        &right,
        SyncMode::MirrorRight,
        PLAIN,
        PLAIN,
        GuardLimits::default(),
    );

    assert_eq!(
        outcome.refusals,
        [GuardRefusal::TooManyRemovals {
            side: SyncSide::Right,
            removing: 4,
            total: 4,
            limit_percent: 50,
        }]
    );
}

#[test]
fn a_mirror_from_an_empty_or_unreadable_root_is_refused() {
    let right = tree(vec![f("a", 1, 1)]);
    let refusal = GuardRefusal::EmptySideWouldMirror { side: SyncSide::Left };
    let limits_off = GuardLimits {
        max_removal_percent: 100,
    };

    for left in [tree(vec![]), unreadable_root()] {
        let pairs = planned(&left, &right, SyncMode::MirrorRight);
        let outcome = check(&pairs, &left, &right, SyncMode::MirrorRight, PLAIN, PLAIN, limits_off);
        assert_eq!(outcome.refusals, std::slice::from_ref(&refusal));
    }
    // Both empty, or a mode that never deletes: nothing to protect.
    let empty = tree(vec![]);
    assert!(
        guard(&empty, &empty, SyncMode::MirrorRight, PLAIN, PLAIN)
            .refusals
            .is_empty()
    );
    assert!(
        guard(&empty, &right, SyncMode::UpdateRight, PLAIN, PLAIN)
            .refusals
            .is_empty()
    );
}

#[test]
fn writes_to_a_read_only_side_or_into_a_route_are_refused_only_when_planned() {
    let left = tree(vec![f("new", 1, 1)]);
    let right = tree(vec![]);
    let read_only = SideFacts {
        read_only: true,
        ..PLAIN
    };
    let in_zip = SideFacts {
        route: Some(SyncRoute::Archive),
        ..PLAIN
    };

    assert_eq!(
        guard(&left, &right, SyncMode::UpdateRight, PLAIN, read_only).refusals,
        [GuardRefusal::ReadOnlyTarget { side: SyncSide::Right }]
    );
    assert_eq!(
        guard(&left, &right, SyncMode::UpdateRight, PLAIN, in_zip).refusals,
        [GuardRefusal::RootInsideRoute {
            side: SyncSide::Right,
            route: SyncRoute::Archive
        }]
    );
    // The left is read but never written.
    assert!(
        guard(&left, &right, SyncMode::UpdateRight, read_only, PLAIN)
            .refusals
            .is_empty()
    );
    assert!(
        guard(&left, &right, SyncMode::CompareOnly, PLAIN, read_only)
            .refusals
            .is_empty()
    );
}

#[test]
fn the_warnings_come_in_the_confirmations_order() {
    let kept = || (1..=4).map(|n| f(&format!("keep{n}"), 1, 1));
    let left = tree([f("older", 1, 1), locked("locked")].into_iter().chain(kept()).collect());
    let right = tree(
        [
            f("older", 1, 9_000),
            f("gone", 1, 1),
            f("gone2", 1, 1),
            f("gone3", 1, 1),
        ]
        .into_iter()
        .chain(kept())
        .collect(),
    );
    let no_trash_s3 = SideFacts {
        has_trash: false,
        dates_are_upload_times: true,
        ..PLAIN
    };

    let outcome = guard(&left, &right, SyncMode::MirrorRight, PLAIN, no_trash_s3);

    assert!(outcome.refusals.is_empty(), "{:?}", outcome.refusals);
    assert_eq!(
        outcome.warnings,
        [
            SyncWarning::OlderOverwritesNewer { count: 1 },
            SyncWarning::PermanentDeletes {
                side: SyncSide::Right,
                count: 3,
            },
            SyncWarning::UnreadableFolders { count: 1 },
            SyncWarning::S3DatesAreUploadTimes { side: SyncSide::Right },
        ]
    );
}

#[test]
fn s3_dates_warn_only_when_a_date_told_a_pair_apart() {
    let left = tree(vec![f("a", 1, 1)]);
    let right = tree(vec![f("a", 1, 1)]);
    let s3 = SideFacts {
        dates_are_upload_times: true,
        ..PLAIN
    };
    assert_eq!(
        guard(&left, &right, SyncMode::MirrorRight, PLAIN, s3),
        GuardOutcome::default()
    );
}

#[test]
fn a_users_older_over_newer_override_counts() {
    let left = tree(vec![f("a", 1, 1)]);
    let right = tree(vec![f("a", 1, 9_000)]);
    let mut pairs = planned(&left, &right, SyncMode::UpdateRight);
    let a = row_at(&pairs, &left, &right, "a");
    assert_eq!(pairs.get(a).action, PlanAction::Skip);

    set_action(&mut pairs, SyncMode::UpdateRight, a, PlanAction::CopyToRight).unwrap();
    let outcome = check(
        &pairs,
        &left,
        &right,
        SyncMode::UpdateRight,
        PLAIN,
        PLAIN,
        GuardLimits::default(),
    );

    assert_eq!(outcome.warnings, [SyncWarning::OlderOverwritesNewer { count: 1 }]);
}

#[test]
fn roots_that_overlap_are_refused_whatever_the_plan() {
    let left = tree(vec![f("a", 1, 1)]);
    let right = tree(vec![f("a", 1, 1)]);
    let nested = SideFacts {
        overlaps_other_root: true,
        ..PLAIN
    };
    for mode in [SyncMode::CompareOnly, SyncMode::MirrorRight] {
        let outcome = guard(&left, &right, mode, nested, PLAIN);
        assert_eq!(outcome.refusals, [GuardRefusal::RootsOverlap], "{mode:?}");
    }
}

#[test]
fn a_person_s_change_past_the_mode_s_promise_runs_with_a_warning() {
    let left = tree(vec![f("a", 1, 9), f("b", 1, 1)]);
    let right = tree(vec![f("a", 1, 1), f("gone", 1, 1), f("old", 1, 1)]);
    let mut pairs = planned(&left, &right, SyncMode::UpdateRight);
    let limits = GuardLimits {
        max_removal_percent: 100,
    };
    let quiet = check(&pairs, &left, &right, SyncMode::UpdateRight, PLAIN, PLAIN, limits);
    assert!(quiet.refusals.is_empty() && quiet.warnings.is_empty(), "{quiet:?}");

    let gone = row_at(&pairs, &left, &right, "gone");
    set_action(&mut pairs, SyncMode::UpdateRight, gone, PlanAction::DeleteRight).unwrap();
    let old = row_at(&pairs, &left, &right, "old");
    set_action(&mut pairs, SyncMode::UpdateRight, old, PlanAction::CopyToLeft).unwrap();
    let outcome = check(&pairs, &left, &right, SyncMode::UpdateRight, PLAIN, PLAIN, limits);
    assert!(outcome.refusals.is_empty(), "{:?}", outcome.refusals);
    assert_eq!(
        outcome.warnings,
        [SyncWarning::ModeDeviation(ModeDeviation {
            mode: SyncMode::UpdateRight,
            removes: 1,
            copies_to_left: 1,
            unmirrored: 0,
        })]
    );
}

#[test]
fn a_row_the_row_rules_refuse_is_refused_whoever_set_it() {
    let left = tree(vec![locked("shared")]);
    let right = tree(vec![d("shared", vec![f("x", 1, 1)])]);
    let mut pairs = planned(&left, &right, SyncMode::MirrorRight);
    // Changed, but a delete of an unknown entry: no `set_action` makes one.
    pairs.get_mut(row_at(&pairs, &left, &right, "shared/x")).action = PlanAction::DeleteRight;
    let outcome = check(
        &pairs,
        &left,
        &right,
        SyncMode::MirrorRight,
        PLAIN,
        PLAIN,
        GuardLimits::default(),
    );
    assert!(
        outcome.refusals.contains(&GuardRefusal::ActionOutsideMode { count: 1 }),
        "{:?}",
        outcome.refusals
    );
}

#[test]
fn a_default_action_outside_its_mode_is_a_planner_bug_and_refused() {
    let left = tree(vec![f("a", 1, 9), f("b", 1, 1)]);
    let right = tree(vec![f("a", 1, 1), f("gone", 1, 1)]);
    let mut pairs = planned(&left, &right, SyncMode::UpdateRight);
    // What no plan would make: a delete and a write to the left as update's own.
    for (path, action) in [("gone", PlanAction::DeleteRight), ("a", PlanAction::CopyToLeft)] {
        let row = pairs.get_mut(row_at(&pairs, &left, &right, path));
        row.default_action = action;
        row.action = action;
    }
    let outcome = check(
        &pairs,
        &left,
        &right,
        SyncMode::UpdateRight,
        PLAIN,
        PLAIN,
        GuardLimits::default(),
    );
    assert!(
        outcome.refusals.contains(&GuardRefusal::ActionOutsideMode { count: 2 }),
        "{:?}",
        outcome.refusals
    );
}

#[test]
fn a_forced_copy_over_a_newer_file_that_differs_by_content_counts_as_older_over_newer() {
    // Content compare: different sizes are `Differs` whatever the times, and update
    // leaves the newer right undecided.
    let left = tree(vec![f("a", 1, 1)]);
    let right = tree(vec![f("a", 2, 9_000)]);
    let options = CompareOptions {
        by: crate::model::CompareBy::Content,
        ..CompareOptions::default()
    };
    let mut pairs = classify(&left, &right, &options);
    plan(&mut pairs, SyncMode::UpdateRight);
    let a = row_at(&pairs, &left, &right, "a");
    assert_eq!(pairs.get(a).action, PlanAction::Undecided);

    set_action(&mut pairs, SyncMode::UpdateRight, a, PlanAction::CopyToRight).unwrap();
    let s3 = SideFacts {
        dates_are_upload_times: true,
        ..PLAIN
    };
    let outcome = check(
        &pairs,
        &left,
        &right,
        SyncMode::UpdateRight,
        PLAIN,
        s3,
        GuardLimits::default(),
    );
    assert_eq!(
        outcome.warnings,
        [
            SyncWarning::OlderOverwritesNewer { count: 1 },
            SyncWarning::S3DatesAreUploadTimes { side: SyncSide::Right },
        ],
        "the times picked the default, so S3's dates matter"
    );
}
