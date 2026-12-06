//! A row's choices (what a click on its arrow cycles through) and the mode a pick
//! switches to when the current one can't take it.

use crate::classify::classify;
use crate::model::{CompareOptions, ItemId, PlanAction, SyncMode, SyncPairs, SyncSide, SyncTree};
use crate::plan::{ActionRefusal, choices, mode_for_action, plan, replan_keeping_changes, set_action};
use crate::test_trees::{d, f, locked, row_at, tree};

use PlanAction::{CopyToLeft, CopyToRight, DeleteLeft, DeleteRight, Nothing, Skip, Undecided};
use SyncMode::{BothWays, CompareOnly, MirrorRight, UpdateRight};

fn options() -> CompareOptions {
    CompareOptions {
        include_hidden: true,
        ..CompareOptions::default()
    }
}

/// Every verdict once: `l` left only, `r` right only, `same`, `ln` left newer, `rn`
/// right newer, `diff` differs (same time, other size), `tc` a type conflict, `eq`
/// a folder both sides have, `shared/x` unknown (the left can't read `shared`).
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

    /// A pick as the session makes it: switch when the mode says so, then set.
    fn pick(&mut self, path: &str, action: PlanAction) -> Result<Option<SyncMode>, ActionRefusal> {
        let item = self.at(path);
        let switch = mode_for_action(&self.pairs, self.mode, item, action)?;
        if let Some(mode) = switch {
            replan_keeping_changes(&mut self.pairs, mode);
            self.mode = mode;
        }
        set_action(&mut self.pairs, self.mode, item, action)?;
        Ok(switch)
    }

    fn action(&self, path: &str) -> PlanAction {
        self.pairs.get(self.at(path)).action
    }
}

#[test]
fn each_verdict_offers_what_some_reachable_mode_takes() {
    let fx = Fixture::new(CompareOnly);
    assert_eq!(fx.choices("l"), vec![Nothing, CopyToRight]);
    assert_eq!(fx.choices("r"), vec![Nothing, CopyToLeft, DeleteRight]);
    assert_eq!(fx.choices("ln"), vec![Nothing, CopyToRight, CopyToLeft]);
    assert_eq!(fx.choices("rn"), vec![Nothing, CopyToRight, CopyToLeft]);
    assert_eq!(fx.choices("diff"), vec![Nothing, CopyToRight, CopyToLeft]);
    assert_eq!(
        fx.choices("tc"),
        vec![Nothing, CopyToRight],
        "a replacement only a mirror makes"
    );
    assert_eq!(fx.choices("same"), vec![Nothing], "an equal file has nothing to pick");
    assert_eq!(
        fx.choices("eq"),
        vec![Nothing, CopyToRight, CopyToLeft],
        "a folder both sides have carries its rows' intent"
    );
    assert_eq!(fx.choices("shared/x"), vec![Nothing], "compare only can't skip");

    let both = Fixture::new(BothWays);
    assert_eq!(both.choices("shared/x"), vec![Undecided, Skip], "unknown: skip only");
    assert_eq!(
        both.choices("rn"),
        vec![CopyToLeft, Skip, CopyToRight],
        "from its current action"
    );
    assert_eq!(both.choices("r"), vec![CopyToLeft, DeleteRight, Skip]);
}

#[test]
fn a_mirror_offers_nothing_to_the_left() {
    let fx = Fixture::new(MirrorRight);
    assert_eq!(fx.choices("rn"), vec![CopyToRight, Skip]);
    assert_eq!(fx.choices("r"), vec![DeleteRight, Skip]);
    assert_eq!(fx.choices("tc"), vec![CopyToRight, Skip]);
    assert_eq!(
        fx.choices("shared/x"),
        vec![Skip],
        "a mirror's unknown row is already skipped"
    );
}

#[test]
fn a_row_the_person_changed_cycles_from_its_own_action() {
    let mut fx = Fixture::new(UpdateRight);
    assert_eq!(fx.choices("r"), vec![Nothing, CopyToLeft, DeleteRight, Skip]);
    fx.pick("r", Skip).expect("a skip");
    assert_eq!(fx.choices("r"), vec![Skip, Nothing, CopyToLeft, DeleteRight]);
}

#[test]
fn the_current_mode_answers_without_a_switch() {
    let fx = Fixture::new(UpdateRight);
    assert_eq!(mode_for_action(&fx.pairs, UpdateRight, fx.at("l"), Skip), Ok(None));
    assert_eq!(
        mode_for_action(&fx.pairs, UpdateRight, fx.at("rn"), CopyToRight),
        Ok(None)
    );
}

#[test]
fn a_pick_switches_to_the_least_permissive_mode_that_takes_it() {
    let fx = Fixture::new(CompareOnly);
    let switch = |path: &str, action: PlanAction| mode_for_action(&fx.pairs, CompareOnly, fx.at(path), action);
    assert_eq!(switch("l", CopyToRight), Ok(Some(UpdateRight)));
    assert_eq!(switch("r", CopyToLeft), Ok(Some(BothWays)));
    assert_eq!(switch("r", DeleteRight), Ok(Some(MirrorRight)));
    assert_eq!(
        switch("tc", CopyToRight),
        Ok(Some(MirrorRight)),
        "a replacement deletes"
    );

    let update = Fixture::new(UpdateRight);
    assert_eq!(
        mode_for_action(&update.pairs, UpdateRight, update.at("rn"), CopyToLeft),
        Ok(Some(BothWays))
    );
    let both = Fixture::new(BothWays);
    assert_eq!(
        mode_for_action(&both.pairs, BothWays, both.at("r"), DeleteRight),
        Ok(Some(MirrorRight))
    );
}

#[test]
fn a_skip_never_switches_and_nothing_reaches_what_no_mode_takes() {
    let fx = Fixture::new(CompareOnly);
    assert_eq!(
        mode_for_action(&fx.pairs, CompareOnly, fx.at("l"), Skip),
        Err(ActionRefusal::CompareOnly)
    );
    assert_eq!(
        mode_for_action(&fx.pairs, CompareOnly, fx.at("l"), DeleteLeft),
        Err(ActionRefusal::SideNotWritten { side: SyncSide::Left }),
        "no mode deletes on the left"
    );
    let mirror = Fixture::new(MirrorRight);
    assert_eq!(
        mode_for_action(&mirror.pairs, MirrorRight, mirror.at("rn"), CopyToLeft),
        Err(ActionRefusal::SideNotWritten { side: SyncSide::Left }),
        "a mirror never switches down"
    );
    assert_eq!(
        mode_for_action(&mirror.pairs, MirrorRight, mirror.at("shared/x"), DeleteRight),
        Err(ActionRefusal::UnknownEntry)
    );
}

#[test]
fn a_switch_keeps_every_row_the_person_changed() {
    let mut fx = Fixture::new(UpdateRight);
    fx.pick("ln", Skip).expect("a skip");
    fx.pick("rn", CopyToRight).expect("older over newer");
    assert_eq!(fx.pick("r", CopyToLeft), Ok(Some(BothWays)));
    assert_eq!(fx.action("ln"), Skip);
    assert_eq!(fx.action("rn"), CopyToRight);
    assert_eq!(fx.action("r"), CopyToLeft);
    assert_eq!(fx.action("l"), CopyToRight, "the new mode's plan for the rest");
}

#[test]
fn a_switch_that_would_drop_a_change_is_refused_and_changes_nothing() {
    let mut fx = Fixture::new(BothWays);
    fx.pick("ln", CopyToLeft).expect("both ways writes the left");
    let before: Vec<PlanAction> = fx.pairs.iter().map(|(_, row)| row.action).collect();
    assert_eq!(
        fx.pick("r", DeleteRight),
        Err(ActionRefusal::ModeConflictsWithYourChoices {
            mode: MirrorRight,
            action: CopyToLeft,
        })
    );
    let after: Vec<PlanAction> = fx.pairs.iter().map(|(_, row)| row.action).collect();
    assert_eq!(before, after);
    assert_eq!(fx.mode, BothWays);
}

#[test]
fn the_picked_row_s_own_change_doesnt_block_its_switch() {
    let mut fx = Fixture::new(BothWays);
    fx.pick("ln", CopyToLeft).expect("both ways writes the left");
    // The pick replaces `ln`'s own copy to the left, so a mirror drops nothing.
    assert_eq!(fx.pick("ln", DeleteRight), Ok(Some(MirrorRight)));
    assert_eq!(fx.action("ln"), DeleteRight);
}

#[test]
fn a_switch_into_a_mirror_plans_the_conflict_and_keeps_the_left() {
    let mut fx = Fixture::new(CompareOnly);
    assert_eq!(fx.pick("tc", CopyToRight), Ok(Some(MirrorRight)));
    assert_eq!(fx.action("tc"), CopyToRight);
    assert_eq!(fx.action("r"), DeleteRight, "a mirror's own plan");
}

#[test]
fn the_conflict_s_wire_words_are_the_frontends() {
    let refusal = ActionRefusal::ModeConflictsWithYourChoices {
        mode: MirrorRight,
        action: CopyToLeft,
    };
    assert_eq!(
        serde_json::to_value(refusal).expect("serializes"),
        serde_json::json!({"type": "modeConflictsWithYourChoices", "mode": "mirrorRight", "action": "copyToLeft"})
    );
}
