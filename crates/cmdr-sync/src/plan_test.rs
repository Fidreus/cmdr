//! Planning: each mode's defaults, a user's changes and their cascades, whole
//! folders against partial ones, and the confirmation's groups.

use crate::classify::{apply_content, classify};
use crate::model::{
    CompareBy, CompareOptions, ContentOutcome, NameFilter, PlanAction, SyncItem, SyncMode, SyncPairs, SyncSide,
    SyncTree, Verdict,
};
use crate::plan::{ActionRefusal, SummaryGroup, SyncSummary, acts_whole, default_action, plan, set_action, summarize};
use crate::test_trees::{actions, d, f, hiding, locked, row_at, tree};

use PlanAction::{CopyToLeft, CopyToRight, DeleteLeft, DeleteRight, Nothing, Skip, Undecided};

fn options() -> CompareOptions {
    CompareOptions {
        include_hidden: true,
        ..CompareOptions::default()
    }
}

fn planned(left: &SyncTree, right: &SyncTree, mode: SyncMode) -> SyncPairs {
    let mut pairs = classify(left, right, &options());
    plan(&mut pairs, mode);
    pairs
}

fn owned(rows: &[(&str, PlanAction)]) -> Vec<(String, PlanAction)> {
    rows.iter().map(|(p, a)| (p.to_string(), *a)).collect()
}

#[test]
fn each_mode_has_its_defaults() {
    use SyncMode::{BothWays, CompareOnly, MirrorRight, UpdateRight};
    use Verdict::{ContentPending, Differs, Equal, LeftNewer, LeftOnly, RightNewer, RightOnly, TypeConflict, Unknown};
    let table = [
        (LeftOnly, [Nothing, CopyToRight, CopyToRight, CopyToRight]),
        (RightOnly, [Nothing, CopyToLeft, Nothing, DeleteRight]),
        (Equal, [Nothing, Nothing, Nothing, Nothing]),
        (LeftNewer, [Nothing, CopyToRight, CopyToRight, CopyToRight]),
        (RightNewer, [Nothing, CopyToLeft, Skip, CopyToRight]),
        (Differs, [Nothing, Undecided, Undecided, CopyToRight]),
        (TypeConflict, [Nothing, Undecided, Undecided, CopyToRight]),
        (Unknown, [Nothing, Undecided, Undecided, Skip]),
        (ContentPending, [Nothing, Undecided, Undecided, Undecided]),
    ];
    for (verdict, by_mode) in table {
        for (mode, expected) in [CompareOnly, BothWays, UpdateRight, MirrorRight]
            .into_iter()
            .zip(by_mode)
        {
            let row = SyncItem {
                parent: None,
                left: None,
                right: None,
                verdict,
                time_order: None,
                default_action: Nothing,
                action: Nothing,
            };
            assert_eq!(default_action(mode, &row), expected, "{verdict:?} in {mode:?}");
        }
    }
}

#[test]
fn a_mirror_replaces_a_conflict_and_a_two_way_plan_leaves_its_subtree_undecided() {
    let left = tree(vec![f("report", 1, 1), d("notes", vec![f("n1", 1, 1)])]);
    let right = tree(vec![d("report", vec![f("r1", 1, 1)]), f("notes", 1, 1)]);

    let mirror = planned(&left, &right, SyncMode::MirrorRight);
    assert_eq!(
        actions(&mirror, &left, &right),
        owned(&[
            ("report", CopyToRight),
            ("report/r1", DeleteRight),
            ("notes", CopyToRight),
            ("notes/n1", CopyToRight),
        ])
    );
    let both = planned(&left, &right, SyncMode::BothWays);
    assert!(both.iter().all(|(_, row)| row.action == Undecided));
}

#[test]
fn the_mode_decides_which_sides_a_user_can_write() {
    let left = tree(vec![f("a", 1, 1), f("conflict", 1, 1)]);
    let right = tree(vec![f("a", 1, 9), f("b", 1, 1), d("conflict", vec![])]);
    let refused = |mode: SyncMode, at: &str, action: PlanAction| {
        let mut pairs = planned(&left, &right, mode);
        let item = row_at(&pairs, &left, &right, at);
        set_action(&mut pairs, mode, item, action).err()
    };

    assert_eq!(
        refused(SyncMode::CompareOnly, "a", Skip),
        Some(ActionRefusal::CompareOnly)
    );
    assert_eq!(refused(SyncMode::CompareOnly, "a", Nothing), None, "its own default");
    assert_eq!(
        refused(SyncMode::UpdateRight, "a", CopyToLeft),
        Some(ActionRefusal::SideNotWritten { side: SyncSide::Left })
    );
    assert_eq!(
        refused(SyncMode::UpdateRight, "b", DeleteRight),
        Some(ActionRefusal::ModeNeverDeletes)
    );
    assert_eq!(
        refused(SyncMode::BothWays, "b", DeleteLeft),
        Some(ActionRefusal::ModeNeverDeletes)
    );
    assert_eq!(
        refused(SyncMode::BothWays, "conflict", CopyToRight),
        Some(ActionRefusal::ModeNeverDeletes),
        "replacing a folder with a file deletes it"
    );
    assert_eq!(
        refused(SyncMode::MirrorRight, "b", CopyToRight),
        Some(ActionRefusal::NoEntry { side: SyncSide::Left })
    );
    assert_eq!(
        refused(SyncMode::MirrorRight, "a", DeleteLeft),
        Some(ActionRefusal::SideNotWritten { side: SyncSide::Left })
    );
    assert_eq!(
        refused(SyncMode::MirrorRight, "a", Undecided),
        Some(ActionRefusal::NotAChoice)
    );
    assert_eq!(
        refused(SyncMode::BothWays, "a", CopyToRight),
        None,
        "older over newer is the user's call"
    );
    assert_eq!(refused(SyncMode::MirrorRight, "a", DeleteRight), None);
}

#[test]
fn an_unknown_pair_can_be_copied_or_skipped_but_never_deleted() {
    let left = tree(vec![locked("shared")]);
    let right = tree(vec![d("shared", vec![f("x", 1, 1)])]);
    let mut pairs = planned(&left, &right, SyncMode::MirrorRight);
    let x = row_at(&pairs, &left, &right, "shared/x");

    assert_eq!(pairs.get(x).action, Skip);
    assert_eq!(
        set_action(&mut pairs, SyncMode::MirrorRight, x, DeleteRight),
        Err(ActionRefusal::UnknownEntry)
    );
}

#[test]
fn a_delete_never_acts_whole_and_a_skipped_child_stays_marked() {
    let left = tree(vec![]);
    let right = tree(vec![d(
        "old",
        vec![f("keep", 1, 1), f("drop", 3, 1), d("sub", vec![f("s", 2, 1)])],
    )]);
    let mut pairs = planned(&left, &right, SyncMode::MirrorRight);
    let at = |pairs: &SyncPairs, p: &str| row_at(pairs, &left, &right, p);
    let old = at(&pairs, "old");
    assert!(pairs.iter().all(|(_, row)| row.action == DeleteRight));
    // The run removes files one by one and a folder only once it's empty, so no
    // delete is ever one recursive item.
    assert!(!acts_whole(&pairs, &left, &right, old));
    assert!(!acts_whole(&pairs, &left, &right, at(&pairs, "old/drop")));

    let keep = at(&pairs, "old/keep");
    set_action(&mut pairs, SyncMode::MirrorRight, keep, Skip).unwrap();

    assert_eq!(
        actions(&pairs, &left, &right),
        owned(&[
            ("old", DeleteRight),
            ("old/keep", Skip),
            ("old/drop", DeleteRight),
            ("old/sub", DeleteRight),
            ("old/sub/s", DeleteRight),
        ])
    );
    let changed: Vec<_> = pairs.iter().filter(|(_, r)| r.action != r.default_action).collect();
    assert_eq!(changed.len(), 1, "only the row the user changed reads as changed");
}

#[test]
fn a_folder_whose_rows_miss_a_filtered_entry_never_acts_whole() {
    let left = tree(vec![]);
    let right = tree(vec![d("old", vec![f("a.txt", 1, 1), f("b.jpg", 1, 1)])]);
    let filtered = CompareOptions {
        filter: NameFilter {
            include: vec!["*.txt".to_string()],
            exclude: Vec::new(),
        },
        ..options()
    };
    let mut pairs = classify(&left, &right, &filtered);
    plan(&mut pairs, SyncMode::MirrorRight);
    let old = row_at(&pairs, &left, &right, "old");

    assert_eq!(pairs.get(old).action, DeleteRight);
    assert!(!acts_whole(&pairs, &left, &right, old), "b.jpg would go with it");

    // The same folder copied: b.jpg would ride along with a whole copy.
    let mut pairs = classify(&right, &left, &filtered);
    plan(&mut pairs, SyncMode::MirrorRight);
    let old = row_at(&pairs, &right, &left, "old");
    assert_eq!(pairs.get(old).action, CopyToRight);
    assert!(!acts_whole(&pairs, &right, &left, old), "b.jpg would ride along");
}

#[test]
fn a_folder_holding_entries_the_walk_left_out_never_copies_whole() {
    let left = tree(vec![hiding("proj", vec![f("a", 1, 1)]), d("plain", vec![f("b", 1, 1)])]);
    let right = tree(vec![]);
    let pairs = planned(&left, &right, SyncMode::UpdateRight);
    assert!(!acts_whole(
        &pairs,
        &left,
        &right,
        row_at(&pairs, &left, &right, "proj")
    ));
    assert!(acts_whole(
        &pairs,
        &left,
        &right,
        row_at(&pairs, &left, &right, "plain")
    ));
}

#[test]
fn a_cascading_copy_never_replaces_a_conflict_where_the_mode_never_deletes() {
    // Update: a left file against a right folder, inside a folder both sides have.
    let left = tree(vec![d("docs", vec![f("x", 1, 1)])]);
    let right = tree(vec![d("docs", vec![d("x", vec![f("r1", 1, 1)])])]);
    let mut pairs = planned(&left, &right, SyncMode::UpdateRight);
    let docs = row_at(&pairs, &left, &right, "docs");
    set_action(&mut pairs, SyncMode::UpdateRight, docs, CopyToRight).unwrap();
    assert!(
        pairs
            .iter()
            .all(|(_, row)| !matches!(row.action, DeleteLeft | DeleteRight)),
        "{:?}",
        actions(&pairs, &left, &right)
    );
    assert_eq!(pairs.get(row_at(&pairs, &left, &right, "docs/x")).action, Undecided);
    assert_eq!(pairs.get(row_at(&pairs, &left, &right, "docs/x/r1")).action, Undecided);

    // Both ways, its mirror image: a left folder against a right file, copied left.
    let left = tree(vec![d("docs", vec![d("x", vec![f("l1", 1, 1)])])]);
    let right = tree(vec![d("docs", vec![f("x", 1, 1)])]);
    let mut pairs = planned(&left, &right, SyncMode::BothWays);
    let docs = row_at(&pairs, &left, &right, "docs");
    set_action(&mut pairs, SyncMode::BothWays, docs, CopyToLeft).unwrap();
    assert!(
        pairs
            .iter()
            .all(|(_, row)| !matches!(row.action, DeleteLeft | DeleteRight)),
        "{:?}",
        actions(&pairs, &left, &right)
    );
    assert_eq!(pairs.get(row_at(&pairs, &left, &right, "docs/x")).action, Undecided);
    assert_eq!(
        pairs.get(row_at(&pairs, &left, &right, "docs/x/l1")).action,
        Undecided,
        "nothing lands under a file that stays"
    );
}

#[test]
fn a_copy_never_pulls_a_conflict_into_a_replacement_where_the_mode_never_deletes() {
    // Update: a left folder against a right file; copying a child would need the
    // file gone.
    let left = tree(vec![d("proj", vec![f("a", 1, 1)])]);
    let right = tree(vec![f("proj", 1, 1)]);
    let mut pairs = planned(&left, &right, SyncMode::UpdateRight);
    let before = actions(&pairs, &left, &right);
    let a = row_at(&pairs, &left, &right, "proj/a");
    assert_eq!(
        set_action(&mut pairs, SyncMode::UpdateRight, a, CopyToRight),
        Err(ActionRefusal::ModeNeverDeletes)
    );
    assert_eq!(actions(&pairs, &left, &right), before, "a refusal changes nothing");

    // A mirror may replace it.
    let mut pairs = planned(&left, &right, SyncMode::MirrorRight);
    let proj = row_at(&pairs, &left, &right, "proj");
    set_action(&mut pairs, SyncMode::MirrorRight, proj, Skip).unwrap();
    set_action(&mut pairs, SyncMode::MirrorRight, a, CopyToRight).unwrap();
    assert_eq!(pairs.get(proj).action, CopyToRight);
}

#[test]
fn skipping_a_folder_skips_what_the_plan_acts_on_and_resetting_restores_it() {
    let left = tree(vec![d("docs", vec![f("same", 1, 1), f("new", 1, 1)])]);
    let right = tree(vec![d("docs", vec![f("same", 1, 1)])]);
    let mut pairs = planned(&left, &right, SyncMode::UpdateRight);
    let docs = row_at(&pairs, &left, &right, "docs");

    set_action(&mut pairs, SyncMode::UpdateRight, docs, Skip).unwrap();
    assert_eq!(
        actions(&pairs, &left, &right),
        owned(&[("docs", Skip), ("docs/same", Nothing), ("docs/new", Skip)])
    );

    set_action(&mut pairs, SyncMode::UpdateRight, docs, Nothing).unwrap();
    assert_eq!(
        actions(&pairs, &left, &right),
        owned(&[("docs", Nothing), ("docs/same", Nothing), ("docs/new", CopyToRight)])
    );
}

#[test]
fn a_copy_cascades_down_and_pulls_its_missing_folders_along() {
    let left = tree(vec![
        d("new", vec![f("a", 1, 1), d("sub", vec![f("b", 1, 1)])]),
        f("x", 1, 1),
    ]);
    let right = tree(vec![f("x", 1, 9)]);
    let mut pairs = planned(&left, &right, SyncMode::BothWays);
    let at = |pairs: &SyncPairs, p: &str| row_at(pairs, &left, &right, p);

    let (new, b) = (at(&pairs, "new"), at(&pairs, "new/sub/b"));
    set_action(&mut pairs, SyncMode::BothWays, new, Skip).unwrap();
    set_action(&mut pairs, SyncMode::BothWays, b, CopyToRight).unwrap();

    assert_eq!(
        actions(&pairs, &left, &right),
        owned(&[
            ("new", CopyToRight),
            ("new/a", Skip),
            ("new/sub", CopyToRight),
            ("new/sub/b", CopyToRight),
            ("x", CopyToLeft),
        ])
    );
    assert!(
        !acts_whole(&pairs, &left, &right, at(&pairs, "new")),
        "created, then filled per row"
    );
    assert!(acts_whole(&pairs, &left, &right, at(&pairs, "new/sub")));
}

#[test]
fn copying_over_a_conflict_deletes_the_replaced_folders_rows() {
    let left = tree(vec![f("report", 1, 1)]);
    let right = tree(vec![d("report", vec![f("r1", 1, 1), d("r2", vec![f("r3", 1, 1)])])]);
    let mut pairs = planned(&left, &right, SyncMode::MirrorRight);
    let report = row_at(&pairs, &left, &right, "report");
    assert!(acts_whole(&pairs, &left, &right, report));

    set_action(&mut pairs, SyncMode::MirrorRight, report, Skip).unwrap();
    assert!(pairs.iter().all(|(_, row)| row.action == Skip));
    set_action(&mut pairs, SyncMode::MirrorRight, report, CopyToRight).unwrap();
    assert_eq!(
        actions(&pairs, &left, &right),
        owned(&[
            ("report", CopyToRight),
            ("report/r1", DeleteRight),
            ("report/r2", DeleteRight),
            ("report/r2/r3", DeleteRight),
        ])
    );
    assert!(acts_whole(&pairs, &left, &right, report));
}

#[test]
fn a_delete_cascades_to_the_rows_with_an_entry_there() {
    let left = tree(vec![d("docs", vec![f("only-left", 1, 1), f("both", 1, 1)])]);
    let right = tree(vec![d("docs", vec![f("both", 1, 1), f("only-right", 1, 1)])]);
    let mut pairs = planned(&left, &right, SyncMode::MirrorRight);
    let docs = row_at(&pairs, &left, &right, "docs");

    set_action(&mut pairs, SyncMode::MirrorRight, docs, DeleteRight).unwrap();

    assert_eq!(
        actions(&pairs, &left, &right),
        owned(&[
            ("docs", DeleteRight),
            ("docs/only-left", CopyToRight),
            ("docs/both", DeleteRight),
            ("docs/only-right", DeleteRight),
        ])
    );
    assert!(!acts_whole(&pairs, &left, &right, docs), "only-left still lands in it");
}

#[test]
fn the_summary_groups_every_copy_and_delete_once() {
    let left = tree(vec![
        f("new", 10, 1),
        f("newer", 20, 9_000),
        f("older", 30, 1),
        d("fresh", vec![f("in", 5, 1)]),
        f("same", 1, 1),
    ]);
    let right = tree(vec![
        f("newer", 2, 1),
        f("older", 3, 9_000),
        f("gone", 7, 1),
        d("stale", vec![f("s", 8, 1)]),
        f("same", 1, 1),
    ]);
    let pairs = planned(&left, &right, SyncMode::MirrorRight);

    let with_trash = summarize(&pairs, &left, &right, true, true);
    assert_eq!(
        with_trash,
        SyncSummary {
            older_overwrites_newer: SummaryGroup {
                files: 1,
                folders: 0,
                bytes: 30
            },
            overwrites: SummaryGroup {
                files: 1,
                folders: 0,
                bytes: 20
            },
            copies_to_right: SummaryGroup {
                files: 2,
                folders: 1,
                bytes: 15
            },
            trash_right: SummaryGroup {
                files: 2,
                folders: 1,
                bytes: 15
            },
            ..SyncSummary::default()
        }
    );
    let without_trash = summarize(&pairs, &left, &right, true, false);
    assert_eq!(without_trash.trash_right, SummaryGroup::default());
    assert_eq!(without_trash.permanent_right, with_trash.trash_right);

    let both = planned(&left, &right, SyncMode::BothWays);
    let summary = summarize(&both, &left, &right, true, true);
    assert_eq!(
        summary.copies_to_left,
        SummaryGroup {
            files: 2,
            folders: 1,
            bytes: 15
        }
    );
    assert_eq!(summary.trash_right, SummaryGroup::default());
}

/// `newer` (left 200, right 100), `same` (both 100), `older` (left 100, right 200):
/// each pair differs in size, so by date and size the equal-time one `Differs`.
fn dated_pairs() -> (SyncTree, SyncTree) {
    let left = tree(vec![f("newer", 1, 200), f("same", 1, 100), f("older", 1, 100)]);
    let right = tree(vec![f("newer", 2, 100), f("same", 2, 100), f("older", 2, 200)]);
    (left, right)
}

#[test]
fn update_copies_a_differing_pair_only_when_the_left_isn_t_older() {
    let (left, right) = dated_pairs();
    let by = |compare: CompareBy| {
        let mut pairs = classify(
            &left,
            &right,
            &CompareOptions {
                by: compare,
                ..options()
            },
        );
        plan(&mut pairs, SyncMode::UpdateRight);
        pairs
    };
    let date_and_size = by(CompareBy::DateAndSize);
    assert_eq!(
        crate::test_trees::verdicts(&date_and_size, &left, &right)[1],
        ("same".to_string(), Verdict::Differs)
    );
    assert_eq!(
        actions(&date_and_size, &left, &right),
        owned(&[("newer", CopyToRight), ("same", CopyToRight), ("older", Skip)]),
        "a newer side is its own verdict; the same time with another size copies"
    );

    // By content, sizes that differ are `Differs` at once, whatever the times.
    let content = by(CompareBy::Content);
    assert_eq!(
        actions(&content, &left, &right),
        owned(&[("newer", CopyToRight), ("same", CopyToRight), ("older", Undecided)])
    );

    // Size only: the person said times don't count, so update can't tell.
    let size_only = by(CompareBy::SizeOnly);
    assert!(size_only.iter().all(|(_, row)| row.action == Undecided));
}

#[test]
fn update_keeps_the_times_through_the_content_pass() {
    // Same sizes, so content starts pending and the pass settles each.
    let left = tree(vec![f("newer", 1, 200), f("same", 1, 100), f("older", 1, 100)]);
    let right = tree(vec![f("newer", 1, 100), f("same", 1, 100), f("older", 1, 200)]);
    let mut pairs = classify(
        &left,
        &right,
        &CompareOptions {
            by: CompareBy::Content,
            ..options()
        },
    );
    plan(&mut pairs, SyncMode::UpdateRight);
    assert!(pairs.iter().all(|(_, row)| row.action == Undecided), "pending");
    let ids: Vec<_> = pairs.iter().map(|(id, _)| id).collect();
    for id in ids {
        assert!(apply_content(
            &mut pairs,
            SyncMode::UpdateRight,
            id,
            ContentOutcome::Differs
        ));
    }
    assert_eq!(
        actions(&pairs, &left, &right),
        owned(&[("newer", CopyToRight), ("same", CopyToRight), ("older", Undecided)])
    );
}

#[test]
fn a_forced_copy_over_a_newer_differing_file_counts_as_older_over_newer() {
    let (left, right) = dated_pairs();
    let mut pairs = classify(
        &left,
        &right,
        &CompareOptions {
            by: CompareBy::Content,
            ..options()
        },
    );
    plan(&mut pairs, SyncMode::UpdateRight);
    let older = row_at(&pairs, &left, &right, "older");
    set_action(&mut pairs, SyncMode::UpdateRight, older, CopyToRight).expect("the person's call");
    let summary = summarize(&pairs, &left, &right, true, true);
    assert_eq!(summary.older_overwrites_newer.files, 1);
    assert_eq!(summary.overwrites.files, 2, "`newer` and `same`");
}

#[test]
fn the_hour_shift_and_the_offset_count_as_the_same_time() {
    let left = tree(vec![f("a", 1, 3_600 + 100)]);
    let right = tree(vec![f("a", 2, 100)]);
    let shifted = CompareOptions {
        by: CompareBy::Content,
        ignore_hour_shift: true,
        ..options()
    };
    let mut pairs = classify(&left, &right, &shifted);
    plan(&mut pairs, SyncMode::UpdateRight);
    assert_eq!(actions(&pairs, &left, &right), owned(&[("a", CopyToRight)]));

    // The right clock runs an hour behind: right 100 + 3,600 is after left 3,000.
    let left = tree(vec![f("a", 1, 3_000)]);
    let offset = CompareOptions {
        by: CompareBy::Content,
        time_offset_secs: 3_600,
        ..options()
    };
    let mut pairs = classify(&left, &right, &offset);
    plan(&mut pairs, SyncMode::UpdateRight);
    assert_eq!(actions(&pairs, &left, &right), owned(&[("a", Undecided)]));
}
