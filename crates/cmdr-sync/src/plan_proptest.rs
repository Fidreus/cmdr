//! The pairing and planning invariants over random tree pairs: every entry in
//! exactly one row, depth-first; a plan run once leaves nothing for a second run;
//! the modes that never delete or never write the left keep to it; and unknown
//! pairs never get a copy or a delete by default; update never plans an older
//! file over a newer one; and a pick that switches the
//! mode never makes a row the person changed illegal, nor drops it.
//!
//! Names come from a tiny alphabet with case twins (`a`, `A`), so folded pairing,
//! collisions, and type conflicts all turn up; some folders are unreadable.

use std::collections::BTreeMap;

use proptest::prelude::*;

use crate::classify::{apply_content, classify};
use crate::model::{
    CompareBy, CompareOptions, ContentOutcome, ItemId, NodeId, NodeKind, PlanAction, SyncMode, SyncNode, SyncPairs,
    SyncTree, SyncTreeBuilder, Verdict,
};
use crate::plan::{allowed, choices, mode_for_action, plan, replan_keeping_changes, set_action, summarize};

/// One side's entries as a model the simulator can change.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Model {
    File {
        size: u64,
        mtime: u64,
    },
    Link {
        mtime: u64,
    },
    Dir {
        readable: bool,
        children: BTreeMap<String, Model>,
    },
}

fn model() -> impl Strategy<Value = Model> {
    let leaf = prop_oneof![
        8 => (0u64..3, prop_oneof![Just(1_000u64), Just(1_001), Just(1_010), Just(5_000)])
            .prop_map(|(size, mtime)| Model::File { size, mtime }),
        1 => Just(Model::Link { mtime: 1_000 }),
        1 => Just(Model::Dir { readable: true, children: BTreeMap::new() }),
    ];
    leaf.prop_recursive(3, 24, 4, |inner| {
        (
            prop::bool::weighted(0.9),
            prop::collection::btree_map(prop::sample::select(vec!["a", "A", "b", "c", "C"]), inner, 0..4),
        )
            .prop_map(|(readable, children)| Model::Dir {
                readable,
                children: children.into_iter().map(|(k, v)| (k.to_string(), v)).collect(),
            })
    })
}

fn root() -> impl Strategy<Value = Model> {
    prop::collection::btree_map(prop::sample::select(vec!["a", "A", "b", "c", "C"]), model(), 0..5).prop_map(
        |children| Model::Dir {
            readable: true,
            children: children.into_iter().map(|(k, v)| (k.to_string(), v)).collect(),
        },
    )
}

fn sync_node(name: &str, model: &Model) -> SyncNode {
    let (kind, size, mtime) = match model {
        Model::File { size, mtime } => (NodeKind::File, Some(*size), Some(*mtime)),
        Model::Link { mtime } => (NodeKind::Symlink, Some(4), Some(*mtime)),
        Model::Dir { .. } => (NodeKind::Dir, None, None),
    };
    SyncNode {
        name: name.to_string(),
        kind,
        size,
        mtime,
    }
}

fn build(model: &Model) -> SyncTree {
    let mut builder = SyncTreeBuilder::new();
    let mut queue = vec![(builder.tree().root(), model)];
    while let Some((id, model)) = queue.pop() {
        let Model::Dir { readable, children } = model else {
            continue;
        };
        if !readable {
            builder.mark_unreadable(id).expect("a folder");
            continue;
        }
        let ids: Vec<NodeId> = builder
            .add_children(id, children.iter().map(|(name, m)| sync_node(name, m)))
            .expect("listed once")
            .collect();
        queue.extend(ids.into_iter().zip(children.values()));
    }
    builder.build()
}

fn options() -> CompareOptions {
    CompareOptions {
        include_hidden: true,
        ..CompareOptions::default()
    }
}

/// Each row's path on each side: the side's own spelling where it has the entry,
/// else the other side's (where a copy lands).
fn paths(pairs: &SyncPairs, left: &SyncTree, right: &SyncTree) -> Vec<[Vec<String>; 2]> {
    let mut out: Vec<[Vec<String>; 2]> = Vec::with_capacity(pairs.item_count());
    for (_, row) in pairs.iter() {
        let name = |own: Option<NodeId>, own_tree: &SyncTree, other: Option<NodeId>, other_tree: &SyncTree| {
            own.map(|id| own_tree.node(id).name.clone())
                .or_else(|| other.map(|id| other_tree.node(id).name.clone()))
                .expect("a row has an entry")
        };
        let mut at = row.parent.map(|p| out[p.index()].clone()).unwrap_or_default();
        at[0].push(name(row.left, left, row.right, right));
        at[1].push(name(row.right, right, row.left, left));
        out.push(at);
    }
    out
}

fn dir_at<'a>(model: &'a mut Model, path: &[String]) -> Option<&'a mut BTreeMap<String, Model>> {
    let Model::Dir { children, .. } = model else {
        return None;
    };
    match path.split_first() {
        None => Some(children),
        Some((first, rest)) => dir_at(children.get_mut(first)?, rest),
    }
}

fn get<'a>(model: &'a Model, path: &[String]) -> Option<&'a Model> {
    let Some((first, rest)) = path.split_first() else {
        return Some(model);
    };
    let Model::Dir { children, .. } = model else {
        return None;
    };
    get(children.get(first)?, rest)
}

/// Runs a plan on the two models the way the write engine would: every file
/// delete, then every folder delete deepest first and only once it's empty (a sync
/// never deletes recursively), then the copies in row order, a folder copy creating
/// the folder and a copy onto another kind landing only where the place is free.
fn run(pairs: &SyncPairs, left: &mut Model, right: &mut Model) {
    let (left_tree, right_tree) = (build(left), build(right));
    let paths = paths(pairs, &left_tree, &right_tree);
    // A delete, and a copy onto an entry of another kind (it goes first).
    let replaced = |row: &crate::model::SyncItem| row.verdict == Verdict::TypeConflict;
    let deleted = |id: ItemId, row: &crate::model::SyncItem| match row.action {
        PlanAction::DeleteRight => row.right.map(|n| (1, right_tree.node(n).kind, id)),
        PlanAction::DeleteLeft => row.left.map(|n| (0, left_tree.node(n).kind, id)),
        PlanAction::CopyToRight if replaced(row) => row.right.map(|n| (1, right_tree.node(n).kind, id)),
        PlanAction::CopyToLeft if replaced(row) => row.left.map(|n| (0, left_tree.node(n).kind, id)),
        _ => None,
    };
    let deletes: Vec<(usize, NodeKind, ItemId)> = pairs.iter().filter_map(|(id, row)| deleted(id, row)).collect();
    for &(side, kind, id) in &deletes {
        if kind != NodeKind::Dir {
            let model = if side == 0 { &mut *left } else { &mut *right };
            remove(model, &paths[id.index()][side]);
        }
    }
    for &(side, kind, id) in deletes.iter().rev() {
        if kind == NodeKind::Dir {
            let model = if side == 0 { &mut *left } else { &mut *right };
            remove_if_empty(model, &paths[id.index()][side]);
        }
    }
    for (id, row) in pairs.iter() {
        let [left_path, right_path] = &paths[id.index()];
        match row.action {
            PlanAction::CopyToRight => copy(left, left_path, right, right_path),
            PlanAction::CopyToLeft => copy(right, right_path, left, left_path),
            _ => {}
        }
    }
}

fn copy(from: &Model, from_path: &[String], to: &mut Model, to_path: &[String]) {
    let Some(source) = get(from, from_path).cloned() else {
        return;
    };
    let (name, parent) = to_path.split_last().expect("a row is below the root");
    let Some(dir) = dir_at(to, parent) else {
        return;
    };
    let landed = match (source, dir.get(name)) {
        (Model::Dir { .. }, Some(Model::Dir { .. })) => return,
        // Another kind still holds the place: the copy expected it gone.
        (Model::Dir { .. }, Some(_)) | (_, Some(Model::Dir { .. })) => return,
        (Model::Dir { .. }, None) => Model::Dir {
            readable: true,
            children: BTreeMap::new(),
        },
        (other, _) => other,
    };
    dir.insert(name.clone(), landed);
}

/// A non-recursive folder delete: only an empty folder goes.
fn remove_if_empty(model: &mut Model, path: &[String]) {
    let (name, parent) = path.split_last().expect("a row is below the root");
    if let Some(dir) = dir_at(model, parent)
        && matches!(dir.get(name), Some(Model::Dir { readable: true, children }) if children.is_empty())
    {
        dir.remove(name);
    }
}

fn remove(model: &mut Model, path: &[String]) {
    let (name, parent) = path.split_last().expect("a row is below the root");
    if let Some(dir) = dir_at(model, parent) {
        dir.remove(name);
    }
}

fn planned(left: &SyncTree, right: &SyncTree, mode: SyncMode) -> SyncPairs {
    let mut pairs = classify(left, right, &options());
    plan(&mut pairs, mode);
    pairs
}

/// Whether `item` or a row above it is a type conflict.
fn under_conflict(pairs: &SyncPairs, item: ItemId) -> bool {
    let mut next = Some(item);
    while let Some(id) = next {
        if pairs.get(id).verdict == Verdict::TypeConflict {
            return true;
        }
        next = pairs.get(id).parent;
    }
    false
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(256))]

    #[test]
    fn every_entry_lands_in_exactly_one_row_depth_first(left in root(), right in root()) {
        let (left_tree, right_tree) = (build(&left), build(&right));
        let pairs = classify(&left_tree, &right_tree, &options());

        let mut seen = [vec![0u8; left_tree.node_count()], vec![0u8; right_tree.node_count()]];
        let mut open: Vec<ItemId> = Vec::new();
        for (id, row) in pairs.iter() {
            // Depth-first pre-order: the parent is the innermost folder still open.
            while open.last().is_some_and(|&last| Some(last) != row.parent) {
                open.pop();
            }
            prop_assert_eq!(open.last().copied(), row.parent);
            open.push(id);
            for (at, node, tree) in [(0, row.left, &left_tree), (1, row.right, &right_tree)] {
                if let Some(node) = node {
                    seen[at][node.index()] += 1;
                    let parent_node = row.parent.map(|p| if at == 0 { pairs.get(p).left } else { pairs.get(p).right });
                    let expected = parent_node.unwrap_or(Some(tree.root()));
                    prop_assert_eq!(tree.parent(node), expected, "a row's entry sits in its parent row's folder");
                }
            }
        }
        for side in &seen {
            prop_assert_eq!(side[0], 0, "the roots have no row");
            prop_assert!(side[1..].iter().all(|&n| n == 1), "{:?}", side);
        }
    }

    #[test]
    fn a_plan_run_once_leaves_nothing_for_a_second_run(left in root(), right in root(), mode in prop_oneof![
        Just(SyncMode::BothWays), Just(SyncMode::UpdateRight), Just(SyncMode::MirrorRight)
    ]) {
        let (mut left_after, mut right_after) = (left.clone(), right.clone());
        let pairs = planned(&build(&left), &build(&right), mode);
        run(&pairs, &mut left_after, &mut right_after);

        let (left_tree, right_tree) = (build(&left_after), build(&right_after));
        let again = planned(&left_tree, &right_tree, mode);
        let (mut left_twice, mut right_twice) = (left_after.clone(), right_after.clone());
        run(&again, &mut left_twice, &mut right_twice);
        prop_assert_eq!(&left_twice, &left_after);
        prop_assert_eq!(&right_twice, &right_after);

        for (id, row) in again.iter() {
            let behind = matches!(row.verdict, Verdict::LeftOnly | Verdict::LeftNewer)
                || (mode == SyncMode::BothWays && matches!(row.verdict, Verdict::RightOnly | Verdict::RightNewer));
            if behind {
                prop_assert!(under_conflict(&again, id), "a copy left {:?} behind", row);
            }
            if mode == SyncMode::MirrorRight && row.verdict != Verdict::Unknown {
                // What a mirror can't finish is what it can't see: a folder whose
                // unreadable child keeps it standing.
                let settled = row.verdict == Verdict::Equal
                    || (row.verdict == Verdict::RightOnly
                        && row.action == PlanAction::DeleteRight
                        && row.right.is_some_and(|n| right_tree.node(n).kind == NodeKind::Dir));
                prop_assert!(settled, "a mirror left {:?}", row);
            }
        }
    }

    #[test]
    fn the_modes_keep_to_the_sides_and_deletes_they_promise(left in root(), right in root()) {
        let (left_tree, right_tree) = (build(&left), build(&right));
        for mode in [SyncMode::CompareOnly, SyncMode::BothWays, SyncMode::UpdateRight, SyncMode::MirrorRight] {
            let pairs = planned(&left_tree, &right_tree, mode);
            for (_, row) in pairs.iter() {
                let action = row.default_action;
                if mode == SyncMode::CompareOnly {
                    prop_assert_eq!(action, PlanAction::Nothing);
                }
                if matches!(mode, SyncMode::BothWays | SyncMode::UpdateRight) {
                    prop_assert!(!matches!(action, PlanAction::DeleteLeft | PlanAction::DeleteRight));
                    prop_assert!(!(row.verdict == Verdict::TypeConflict
                        && matches!(action, PlanAction::CopyToLeft | PlanAction::CopyToRight)));
                }
                if matches!(mode, SyncMode::UpdateRight | SyncMode::MirrorRight) {
                    prop_assert!(!matches!(action, PlanAction::CopyToLeft | PlanAction::DeleteLeft));
                }
                if row.verdict == Verdict::Unknown {
                    prop_assert!(matches!(action, PlanAction::Nothing | PlanAction::Skip | PlanAction::Undecided));
                }
                if let Some(parent) = row.parent && pairs.get(parent).verdict == Verdict::Unknown {
                    prop_assert_eq!(row.verdict, Verdict::Unknown, "an unknown folder's subtree is unknown");
                }
            }
        }
        // A mirror never changes the left.
        let mut left_after = left.clone();
        let mut right_after = right.clone();
        run(&planned(&left_tree, &right_tree, SyncMode::MirrorRight), &mut left_after, &mut right_after);
        prop_assert_eq!(left_after, left);
    }

    #[test]
    fn every_change_a_person_makes_keeps_to_the_modes_promise(
        left in root(),
        right in root(),
        mode in prop_oneof![
            Just(SyncMode::CompareOnly), Just(SyncMode::BothWays), Just(SyncMode::UpdateRight), Just(SyncMode::MirrorRight)
        ],
        changes in prop::collection::vec((any::<prop::sample::Index>(), action()), 0..12),
    ) {
        let (left_tree, right_tree) = (build(&left), build(&right));
        let mut pairs = planned(&left_tree, &right_tree, mode);
        if pairs.item_count() == 0 {
            return Ok(());
        }
        for (at, action) in changes {
            let item = pairs.iter().nth(at.index(pairs.item_count())).map(|(id, _)| id).expect("a row");
            let before: Vec<PlanAction> = pairs.iter().map(|(_, row)| row.action).collect();
            if set_action(&mut pairs, mode, item, action).is_err() {
                let after: Vec<PlanAction> = pairs.iter().map(|(_, row)| row.action).collect();
                prop_assert_eq!(before, after, "a refusal changes nothing");
            }
        }
        for (id, row) in pairs.iter() {
            let action = row.action;
            let copies = matches!(action, PlanAction::CopyToLeft | PlanAction::CopyToRight);
            let deletes = matches!(action, PlanAction::DeleteLeft | PlanAction::DeleteRight);
            if mode == SyncMode::CompareOnly {
                prop_assert!(!copies && !deletes, "{:?}", row);
            }
            if matches!(mode, SyncMode::BothWays | SyncMode::UpdateRight) {
                prop_assert!(!deletes, "a delete in {:?}: {:?}", mode, row);
                prop_assert!(!(copies && row.verdict == Verdict::TypeConflict), "a replacement in {:?}: {:?}", mode, row);
            }
            if matches!(mode, SyncMode::UpdateRight | SyncMode::MirrorRight) {
                prop_assert!(!matches!(action, PlanAction::CopyToLeft | PlanAction::DeleteLeft), "{:?}", row);
            }
            if row.verdict == Verdict::Unknown {
                prop_assert!(!deletes, "{:?}", row);
            }
            match action {
                PlanAction::CopyToRight => prop_assert!(row.left.is_some()),
                PlanAction::CopyToLeft => prop_assert!(row.right.is_some()),
                PlanAction::DeleteRight => prop_assert!(row.right.is_some()),
                PlanAction::DeleteLeft => prop_assert!(row.left.is_some()),
                _ => {}
            }
            // A copy lands only where the entry of another kind above it goes.
            if copies {
                let (copy, delete) = if action == PlanAction::CopyToRight {
                    (PlanAction::CopyToRight, PlanAction::DeleteRight)
                } else {
                    (PlanAction::CopyToLeft, PlanAction::DeleteLeft)
                };
                let mut next = row.parent;
                while let Some(up) = next {
                    let above = pairs.get(up);
                    if above.verdict == Verdict::TypeConflict {
                        prop_assert!(
                            above.action == copy || above.action == delete,
                            "{:?} lands under a conflict left as {:?}", id, above.action
                        );
                    }
                    next = above.parent;
                }
            }
        }
        if mode == SyncMode::MirrorRight {
            let (mut left_after, mut right_after) = (left.clone(), right.clone());
            run(&pairs, &mut left_after, &mut right_after);
            prop_assert_eq!(left_after, left, "a mirror never changes the left");
        }
    }
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(256))]

    #[test]
    fn a_pick_that_switches_the_mode_keeps_every_change_and_the_new_mode_s_promise(
        left in root(),
        right in root(),
        mode in prop_oneof![
            Just(SyncMode::CompareOnly), Just(SyncMode::BothWays), Just(SyncMode::UpdateRight), Just(SyncMode::MirrorRight)
        ],
        picks in prop::collection::vec((any::<prop::sample::Index>(), action(), any::<bool>()), 0..16),
    ) {
        let (left_tree, right_tree) = (build(&left), build(&right));
        let mut pairs = planned(&left_tree, &right_tree, mode);
        if pairs.item_count() == 0 {
            return Ok(());
        }
        let mut mode = mode;
        for (at, action, cycle) in picks {
            let item = pairs.iter().nth(at.index(pairs.item_count())).map(|(id, _)| id).expect("a row");
            // Half the picks are a click on the arrow: the row's next choice.
            let action = if cycle {
                let offered = choices(&pairs, mode, item);
                prop_assert_eq!(offered.first().copied(), Some(pairs.get(item).action), "choices start at the action");
                match offered.get(1) {
                    Some(&next) => next,
                    None => continue,
                }
            } else {
                action
            };
            let before: Vec<PlanAction> = pairs.iter().map(|(_, row)| row.action).collect();
            let changed: Vec<(ItemId, PlanAction)> = pairs
                .iter()
                .filter(|&(id, row)| id != item && row.action != row.default_action)
                .map(|(id, row)| (id, row.action))
                .collect();
            match mode_for_action(&pairs, mode, item, action) {
                Err(_) => {
                    let after: Vec<PlanAction> = pairs.iter().map(|(_, row)| row.action).collect();
                    prop_assert_eq!(&before, &after, "a refusal changes nothing");
                    prop_assert!(!cycle || action == pairs.get(item).default_action || !changed.is_empty(),
                        "a row's choice is refused only over the person's other changes: {:?} on {:?}", action, pairs.get(item));
                    continue;
                }
                Ok(Some(wider)) => {
                    prop_assert!(wider != mode);
                    for &(id, kept) in &changed {
                        prop_assert!(allowed(wider, pairs.get(id), kept).is_ok(), "{:?} can't keep {:?}", wider, kept);
                    }
                    replan_keeping_changes(&mut pairs, wider);
                    for &(id, kept) in &changed {
                        prop_assert_eq!(pairs.get(id).action, kept, "a switch keeps the person's change");
                    }
                    mode = wider;
                }
                Ok(None) => {}
            }
            prop_assert!(set_action(&mut pairs, mode, item, action).is_ok(), "the mode a pick switched to takes it");
            for (_, row) in pairs.iter() {
                prop_assert!(allowed(mode, row, row.action).is_ok(), "{:?} in {:?}", row, mode);
            }
        }
        if mode == SyncMode::MirrorRight {
            let (mut left_after, mut right_after) = (left.clone(), right.clone());
            run(&pairs, &mut left_after, &mut right_after);
            prop_assert_eq!(left_after, left, "a mirror never changes the left");
        }
    }
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(256))]

    #[test]
    fn update_never_plans_an_older_file_over_a_newer_one(
        left in root(),
        right in root(),
        by in prop_oneof![Just(CompareBy::DateAndSize), Just(CompareBy::Content), Just(CompareBy::SizeOnly)],
        outcomes in prop::collection::vec(prop_oneof![Just(ContentOutcome::Same), Just(ContentOutcome::Differs)], 0..32),
    ) {
        let (left_tree, right_tree) = (build(&left), build(&right));
        let options = CompareOptions { by, ..options() };
        let mut pairs = classify(&left_tree, &right_tree, &options);
        plan(&mut pairs, SyncMode::UpdateRight);
        // The content pass settles the pending pairs, in any mix.
        let pending: Vec<ItemId> = pairs.iter().filter(|(_, row)| row.verdict == Verdict::ContentPending).map(|(id, _)| id).collect();
        for (id, outcome) in pending.into_iter().zip(outcomes.into_iter().cycle()) {
            apply_content(&mut pairs, SyncMode::UpdateRight, id, outcome);
        }
        let tolerance = options.tolerance_secs;
        for (_, row) in pairs.iter() {
            let (Some(l), Some(r)) = (row.left, row.right) else { continue };
            let (l, r) = (left_tree.node(l), right_tree.node(r));
            if let (Some(lt), Some(rt)) = (l.mtime, r.mtime)
                && rt > lt + tolerance
                && row.default_action == PlanAction::CopyToRight
            {
                prop_assert!(false, "an older left over a newer right by default: {:?}", row);
            }
        }
        prop_assert_eq!(summarize(&pairs, &left_tree, &right_tree, true, true).older_overwrites_newer.files, 0);
    }
}

fn action() -> impl Strategy<Value = PlanAction> {
    prop_oneof![
        Just(PlanAction::Nothing),
        Just(PlanAction::CopyToRight),
        Just(PlanAction::CopyToLeft),
        Just(PlanAction::DeleteLeft),
        Just(PlanAction::DeleteRight),
        Just(PlanAction::Skip),
        Just(PlanAction::Undecided),
    ]
}
