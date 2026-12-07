//! A person's picks across modes: a row's choices (what a click on its arrow
//! cycles through), picks past the mode's promise, the deviation they add up to,
//! and a mode change that keeps them.

use crate::classify::classify;
use crate::model::{CompareOptions, ItemId, PlanAction, SyncMode, SyncPairs, SyncTree};
use crate::plan::{ActionRefusal, ModeDeviation, choices, deviation, plan, replan_keeping_changes, set_action};
use crate::test_trees::{d, f, locked, row_at, tree};

use PlanAction::{CopyToLeft, CopyToRight, DeleteLeft, DeleteRight, Nothing, Skip, Undecided};
use SyncMode::{BothWays, CompareOnly, MirrorRight, UpdateRight};

fn options() -> CompareOptions {
    CompareOptions {
        include_hidden: true,
        ..CompareOptions::default()
    }
}

/// Every verdict once: `l` left only, `r` and `r2` right only, `same`, `ln` left
/// newer, `rn` right newer, `diff` differs (same time, other size), `tc` a type
/// conflict, `eq` a folder both sides have, `shared/x` unknown (the left can't read
/// `shared`).
fn trees() -> (SyncTree, SyncTree) {
    let left = tree(vec![
        f("l", 1, 1),
        f("same", 1, 1),
        f("ln", 1, 100),
        f("rn", 1, 1),
        f("diff", 1, 1),
        f("tc", 1, 1),
        d("eq", vec![f("inner", 1, 1)]),
        locked("shared"),
    ]);
    let right = tree(vec![
        f("r", 1, 1),
        f("r2", 1, 1),
        f("same", 1, 1),
        f("ln", 1, 1),
        f("rn", 1, 100),
        f("diff", 2, 1),
        d("tc", vec![]),
        d("eq", vec![f("inner", 1, 1)]),
        d("shared", vec![f("x", 1, 1)]),
    ]);
    (left, right)
}

struct Fixture {
    left: SyncTree,
    right: SyncTree,
    pairs: SyncPairs,
    mode: SyncMode,
}

impl Fixture {
    fn new(mode: SyncMode) -> Self {
        let (left, right) = trees();
        let mut pairs = classify(&left, &right, &options());
        plan(&mut pairs, mode);
        Self {
            left,
            right,
            pairs,
            mode,
        }
    }

    fn at(&self, path: &str) -> ItemId {
        row_at(&self.pairs, &self.left, &self.right, path)
    }

    fn choices(&self, path: &str) -> Vec<PlanAction> {
        choices(&self.pairs, self.mode, self.at(path))
    }

    fn pick(&mut self, path: &str, action: PlanAction) -> Result<(), ActionRefusal> {
        let item = self.at(path);
        set_action(&mut self.pairs, self.mode, item, action)
    }

    /// The Mode control's switch: the new mode's plan, the person's changes kept.
    fn switch(&mut self, mode: SyncMode) {
        replan_keeping_changes(&mut self.pairs, mode);
        self.mode = mode;
    }

    fn action(&self, path: &str) -> PlanAction {
        self.pairs.get(self.at(path)).action
    }

    fn deviation(&self) -> Option<ModeDeviation> {
        deviation(&self.pairs, self.mode)
    }
}

fn deviated(mode: SyncMode, removes: u64, copies_to_left: u64, unmirrored: u64) -> Option<ModeDeviation> {
    Some(ModeDeviation {
        mode,
        removes,
        copies_to_left,
        unmirrored,
    })
}

#[test]
fn each_verdict_offers_every_action_the_row_allows_whatever_the_mode() {
    let both = Fixture::new(BothWays);
    assert_eq!(both.choices("l"), vec![CopyToRight, DeleteLeft, Skip]);
    assert_eq!(both.choices("r"), vec![CopyToLeft, DeleteRight, Skip]);
    assert_eq!(
        both.choices("rn"),
        vec![CopyToLeft, DeleteRight, DeleteLeft, Skip, CopyToRight],
        "from its current action"
    );
    assert_eq!(
        both.choices("tc"),
        vec![Undecided, CopyToRight, CopyToLeft, DeleteRight, DeleteLeft, Skip],
        "a replacement either way"
    );
    assert_eq!(both.choices("same"), vec![Nothing], "an equal file has nothing to pick");
    assert_eq!(
        both.choices("eq"),
        vec![Nothing, CopyToRight, CopyToLeft, DeleteRight, DeleteLeft, Skip],
        "a folder both sides have carries its rows' intent"
    );
    assert_eq!(both.choices("shared/x"), vec![Undecided, Skip], "unknown: skip only");

    let update = Fixture::new(UpdateRight);
    assert_eq!(update.choices("r"), vec![Nothing, CopyToLeft, DeleteRight, Skip]);
    let mirror = Fixture::new(MirrorRight);
    assert_eq!(
        mirror.choices("rn"),
        vec![CopyToRight, CopyToLeft, DeleteRight, DeleteLeft, Skip]
    );
    assert_eq!(
        mirror.choices("shared/x"),
        vec![Skip],
        "a mirror's unknown row is already skipped"
    );
}

#[test]
fn compare_only_offers_nothing_to_pick() {
    let fx = Fixture::new(CompareOnly);
    for path in ["l", "r", "rn", "tc", "eq", "same", "shared/x"] {
        assert_eq!(fx.choices(path), vec![Nothing], "{path}");
    }
}

#[test]
fn a_row_the_person_changed_cycles_from_its_own_action() {
    let mut fx = Fixture::new(UpdateRight);
    fx.pick("r", Skip).expect("a skip");
    assert_eq!(fx.choices("r"), vec![Skip, Nothing, CopyToLeft, DeleteRight]);
}

#[test]
fn every_offered_choice_is_taken() {
    for mode in [BothWays, UpdateRight, MirrorRight] {
        let fx = Fixture::new(mode);
        for (item, _) in fx.pairs.iter() {
            for action in choices(&fx.pairs, mode, item) {
                let mut pairs = fx.pairs.clone();
                assert_eq!(
                    set_action(&mut pairs, mode, item, action),
                    Ok(()),
                    "{action:?} on {:?} in {mode:?}",
                    fx.pairs.get(item)
                );
            }
        }
    }
}

#[test]
fn deleting_one_right_only_file_in_update_deletes_only_that_file() {
    // The regression: F8 on one right-only file once switched the plan to a mirror,
    // which marked every right-only file for deletion.
    let mut fx = Fixture::new(UpdateRight);
    fx.pick("r", DeleteRight).expect("a person's delete");
    assert_eq!(fx.mode, UpdateRight);
    assert_eq!(fx.action("r"), DeleteRight);
    assert_eq!(fx.action("r2"), Nothing, "the other right-only file stays");
    assert_eq!(fx.deviation(), deviated(UpdateRight, 1, 0, 0));
}

#[test]
fn update_deviates_on_a_delete_a_replacement_or_a_copy_to_the_left() {
    let mut fx = Fixture::new(UpdateRight);
    assert_eq!(fx.deviation(), None, "its own plan keeps its promise");
    fx.pick("l", Skip).expect("a skip");
    assert_eq!(fx.deviation(), None, "a skip writes nothing");
    fx.pick("rn", CopyToLeft).expect("a copy to the left");
    assert_eq!(fx.deviation(), deviated(UpdateRight, 0, 1, 0));
    fx.pick("tc", CopyToRight).expect("a replacement");
    assert_eq!(fx.deviation(), deviated(UpdateRight, 1, 1, 0));
    fx.pick("r2", DeleteRight).expect("a delete");
    assert_eq!(fx.deviation(), deviated(UpdateRight, 2, 1, 0));
    fx.pick("rn", Skip).expect("a skip");
    fx.pick("tc", Undecided).expect("a reset");
    fx.pick("r2", Nothing).expect("a reset");
    assert_eq!(fx.deviation(), None, "undone, the promise holds again");
}

#[test]
fn both_ways_deviates_only_on_a_delete() {
    let mut fx = Fixture::new(BothWays);
    fx.pick("ln", CopyToLeft).expect("both ways writes the left");
    assert_eq!(fx.deviation(), None);
    fx.pick("r", DeleteRight).expect("a delete");
    fx.pick("l", DeleteLeft).expect("a delete");
    assert_eq!(fx.deviation(), deviated(BothWays, 2, 0, 0));
}

#[test]
fn a_mirror_deviates_on_any_change_that_leaves_the_right_unlike_the_left() {
    let mut fx = Fixture::new(MirrorRight);
    assert_eq!(fx.deviation(), None);
    fx.pick("l", Skip).expect("a skip");
    fx.pick("r", Skip).expect("a skip");
    fx.pick("rn", CopyToLeft).expect("a copy to the left");
    fx.pick("ln", DeleteRight).expect("a delete of a file the left has");
    assert_eq!(fx.deviation(), deviated(MirrorRight, 0, 0, 4));
    fx.pick("same", CopyToRight).expect("a copy of an equal file");
    assert_eq!(fx.deviation(), deviated(MirrorRight, 0, 0, 4), "still a copy");
}

#[test]
fn switching_the_mode_keeps_the_person_s_changes() {
    let mut fx = Fixture::new(UpdateRight);
    fx.pick("ln", Skip).expect("a skip");
    fx.pick("rn", CopyToRight).expect("older over newer");
    fx.pick("r", DeleteRight).expect("a delete");
    fx.switch(BothWays);
    assert_eq!(fx.action("ln"), Skip);
    assert_eq!(fx.action("rn"), CopyToRight);
    assert_eq!(fx.action("r"), DeleteRight);
    assert_eq!(fx.action("r2"), CopyToLeft, "the new mode's plan for the rest");
    assert_eq!(fx.deviation(), deviated(BothWays, 1, 0, 0));

    fx.switch(MirrorRight);
    assert_eq!(fx.action("ln"), Skip);
    assert_eq!(fx.action("r"), DeleteRight, "now the mirror's own plan");
    assert_eq!(fx.deviation(), deviated(MirrorRight, 0, 0, 1), "the skip");
}

#[test]
fn compare_only_plans_nothing_and_refuses_a_pick() {
    let mut fx = Fixture::new(UpdateRight);
    fx.pick("r", DeleteRight).expect("a delete");
    fx.switch(CompareOnly);
    assert!(fx.pairs.iter().all(|(_, row)| row.action == Nothing));
    assert_eq!(fx.deviation(), None);
    assert_eq!(fx.pick("l", CopyToRight), Err(ActionRefusal::CompareOnly));
}

#[test]
fn the_deviation_s_wire_words_are_the_frontends() {
    assert_eq!(
        serde_json::to_value(ModeDeviation {
            mode: UpdateRight,
            removes: 2,
            copies_to_left: 1,
            unmirrored: 0,
        })
        .expect("serializes"),
        serde_json::json!({"mode": "updateRight", "removes": 2, "copiesToLeft": 1, "unmirrored": 0})
    );
}
