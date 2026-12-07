//! Turns verdicts into actions: a [`SyncMode`] gives each pair its default
//! [`PlanAction`], and the user's changes layer on top (`SyncItem::action`; a row
//! the user changed is one whose `action` isn't its `default_action`). Pure and
//! wasm-clean.
//!
//! - [`default_action`] / [`plan`]: the mode's choice per verdict, for every row.
//! - [`set_action`]: a person's change, cascading to a folder's subtree.
//! - [`replan_keeping_changes`]: a mode change that keeps the person's changes.
//!   [`choices`]: what a row's arrow cycles through.
//! - `deviation`: how the person's changes break the mode's promise.
//! - [`acts_whole`]: whether a folder row's copy covers the folder as one item.
//! - [`summarize`]: the confirmation's groups.
//!
//! A mode is a default plan with a promise (`keeps_promise`, the rule every
//! DEFAULT action keeps and `guards::check` holds them to): `CompareOnly` writes
//! nothing; `BothWays` copies either way and never deletes; `UpdateRight` copies
//! left to right, never deletes, and never changes the left; `MirrorRight` makes
//! the right an exact copy of the left. A type conflict's copy replaces the other
//! entry, so it counts as a delete.
//!
//! A person's change may go past that promise: only the row's own rules refuse it
//! (`row_allows`: nothing to copy from a side with no entry, no delete of an entry
//! the comparison couldn't see), and compare-only refuses every pick, since nothing
//! runs there. `deviation` counts what broke the promise, for the Mode control
//! and the review.
//!
//! Folders (`DETAILS.md` § "Planning a folder"): a folder row's action is the
//! folder's intent, and setting it cascades to its subtree. A run never deletes
//! recursively: it deletes each reviewed file and removes a folder only once it's
//! empty, so a skipped child keeps its folder. A copy is one recursive item only
//! when [`acts_whole`] says so. A copy pulls its missing folders along: copying a
//! file into a one-sided folder sets that folder's copy too (replacing an entry of
//! another kind there).

use serde::{Deserialize, Serialize};

use crate::model::{ItemId, NodeId, NodeKind, PlanAction, SyncItem, SyncMode, SyncPairs, SyncSide, SyncTree, Verdict};

/// The mode's choice for one row, before the user changes anything: its verdict,
/// and for update its times too. An unknown or pending pair is never a guess:
/// `Undecided` where the mode would act on it, `Skip` in a mirror (whose run
/// leaves it). Update copies a pair that `Differs` (by size or content) only when
/// the left is newer or the times match (`SyncItem::time_order`): ❌ never an older
/// file over a newer one by default. A newer right, or no time to tell, stays
/// `Undecided` for the person.
pub fn default_action(mode: SyncMode, row: &SyncItem) -> PlanAction {
    use PlanAction::{CopyToLeft, CopyToRight, DeleteRight, Nothing, Skip, Undecided};
    use Verdict::{ContentPending, Differs, Equal, LeftNewer, LeftOnly, RightNewer, RightOnly, TypeConflict, Unknown};
    match (mode, row.verdict) {
        (SyncMode::CompareOnly, _) | (_, Equal) => Nothing,
        (SyncMode::BothWays, LeftOnly | LeftNewer) => CopyToRight,
        (SyncMode::BothWays, RightOnly | RightNewer) => CopyToLeft,
        (SyncMode::BothWays, Differs | TypeConflict | Unknown | ContentPending) => Undecided,
        (SyncMode::UpdateRight, LeftOnly | LeftNewer) => CopyToRight,
        (SyncMode::UpdateRight, Differs) => match row.time_order {
            Some(std::cmp::Ordering::Greater | std::cmp::Ordering::Equal) => CopyToRight,
            Some(std::cmp::Ordering::Less) | None => Undecided,
        },
        (SyncMode::UpdateRight, RightOnly) => Nothing,
        (SyncMode::UpdateRight, RightNewer) => Skip,
        (SyncMode::UpdateRight, TypeConflict | Unknown | ContentPending) => Undecided,
        (SyncMode::MirrorRight, LeftOnly | LeftNewer | RightNewer | Differs | TypeConflict) => CopyToRight,
        (SyncMode::MirrorRight, RightOnly) => DeleteRight,
        (SyncMode::MirrorRight, Unknown) => Skip,
        (SyncMode::MirrorRight, ContentPending) => Undecided,
    }
}

/// Fills `default_action` on every row and resets `action` to it. A row under a
/// type conflict the mode doesn't replace takes that conflict's action
/// (`Undecided` or `Skip`): its subtree can't be copied into a place the other
/// side's entry holds.
pub fn plan(pairs: &mut SyncPairs, mode: SyncMode) {
    let ids: Vec<ItemId> = pairs.iter().map(|(id, _)| id).collect();
    // A row's inherited action, by index: its type-conflict ancestor's.
    let mut inherited: Vec<Option<PlanAction>> = Vec::with_capacity(ids.len());
    for id in ids {
        let row = *pairs.get(id);
        let from_parent = row.parent.and_then(|parent| {
            let parent_row = pairs.get(parent);
            inherited[parent.index()].or_else(|| {
                (parent_row.verdict == Verdict::TypeConflict && !is_copy(parent_row.default_action))
                    .then_some(parent_row.default_action)
            })
        });
        let action = from_parent.unwrap_or_else(|| default_action(mode, &row));
        inherited.push(from_parent);
        let row = pairs.get_mut(id);
        row.default_action = action;
        row.action = action;
    }
}

/// Why `set_action` left a row as it was. Typed, so the dialog words it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(tag = "type", rename_all = "camelCase", rename_all_fields = "camelCase")]
pub enum ActionRefusal {
    /// The mode only compares: nothing runs, so there's nothing to pick.
    CompareOnly,
    /// The side the action reads or deletes has no entry here.
    NoEntry {
        /// The side without one.
        side: SyncSide,
    },
    /// A delete of a pair the comparison couldn't see into.
    UnknownEntry,
    /// `Nothing` and `Undecided` are the plan's words, not choices; setting a row
    /// back to its `default_action` is always taken.
    NotAChoice,
}

/// A person's change to one row, taken whatever the mode's promise (only the row's
/// own rules and compare-only refuse it). Setting a row's own `default_action`
/// resets it and its subtree. Otherwise the action cascades to the subtree, row by
/// row where the row allows it: a copy to every row with an entry to copy (and,
/// under a type conflict it replaces, a delete of the other side's entries), a
/// delete to every row with an entry there, a skip to every row the plan acts on.
/// Unknown rows keep their action, and equal rows keep `Nothing`. A copy also sets
/// every folder above the row that the target lacks (or holds as another kind), so
/// the copy has somewhere to land.
pub fn set_action(
    pairs: &mut SyncPairs,
    mode: SyncMode,
    item: ItemId,
    action: PlanAction,
) -> Result<(), ActionRefusal> {
    let row = *pairs.get(item);
    check(mode, &row, action)?;
    let pulls = if is_copy(action) {
        ancestors_to_pull(pairs, item, action)
    } else {
        Vec::new()
    };
    pairs.get_mut(item).action = action;
    for &id in &pulls {
        pairs.get_mut(id).action = action;
    }
    let subtree = subtree(pairs, item);
    if action == row.default_action {
        for id in subtree {
            let row = pairs.get_mut(id);
            row.action = row.default_action;
        }
        return Ok(());
    }
    match action {
        PlanAction::Skip => {
            for id in subtree {
                let row = pairs.get_mut(id);
                row.action = if row.default_action == PlanAction::Nothing {
                    PlanAction::Nothing
                } else {
                    PlanAction::Skip
                };
            }
        }
        PlanAction::DeleteLeft | PlanAction::DeleteRight => {
            for id in subtree {
                let row = pairs.get_mut(id);
                if row_allows(row, action).is_ok() {
                    row.action = action;
                }
            }
        }
        PlanAction::CopyToRight | PlanAction::CopyToLeft => cascade_copy(pairs, item, &subtree, action),
        PlanAction::Nothing | PlanAction::Undecided => {}
    }
    Ok(())
}

fn check(mode: SyncMode, row: &SyncItem, action: PlanAction) -> Result<(), ActionRefusal> {
    if action == row.default_action {
        return Ok(());
    }
    if mode == SyncMode::CompareOnly {
        return Err(ActionRefusal::CompareOnly);
    }
    if matches!(action, PlanAction::Nothing | PlanAction::Undecided) {
        return Err(ActionRefusal::NotAChoice);
    }
    row_allows(row, action)
}

/// The row's own rules, whatever the mode: a copy needs an entry to copy, and a
/// delete an entry to delete that the comparison saw. Every row change obeys them
/// (the person's own, a cascade's, a pulled folder's), and `guards::check` holds a
/// whole plan to them. `Nothing`, `Undecided`, and `Skip` write nothing, so they
/// always do.
pub(crate) fn row_allows(row: &SyncItem, action: PlanAction) -> Result<(), ActionRefusal> {
    match action {
        PlanAction::Nothing | PlanAction::Undecided | PlanAction::Skip => Ok(()),
        PlanAction::CopyToRight | PlanAction::CopyToLeft => {
            let (from, _) = copy_sides(action);
            match entry(row, from) {
                Some(_) => Ok(()),
                None => Err(ActionRefusal::NoEntry { side: from }),
            }
        }
        PlanAction::DeleteLeft | PlanAction::DeleteRight => {
            let side = if action == PlanAction::DeleteLeft {
                SyncSide::Left
            } else {
                SyncSide::Right
            };
            if entry(row, side).is_none() {
                return Err(ActionRefusal::NoEntry { side });
            }
            if row.verdict == Verdict::Unknown {
                return Err(ActionRefusal::UnknownEntry);
            }
            Ok(())
        }
    }
}

/// Whether `action` on `row` keeps what `mode` promises: compare-only writes
/// nothing, both ways and update never delete (a type conflict's copy replaces the
/// other entry, so it counts), and update and a mirror never write the left. Every
/// DEFAULT action keeps it; a default that doesn't is a planner bug, which
/// `guards::check` refuses.
pub(crate) fn keeps_promise(mode: SyncMode, row: &SyncItem, action: PlanAction) -> bool {
    let replaces = row.verdict == Verdict::TypeConflict;
    match action {
        PlanAction::Nothing | PlanAction::Undecided | PlanAction::Skip => true,
        PlanAction::CopyToRight => match mode {
            SyncMode::CompareOnly => false,
            SyncMode::BothWays | SyncMode::UpdateRight => !replaces,
            SyncMode::MirrorRight => true,
        },
        PlanAction::CopyToLeft => mode == SyncMode::BothWays && !replaces,
        PlanAction::DeleteRight => mode == SyncMode::MirrorRight,
        PlanAction::DeleteLeft => false,
    }
}

fn writes(action: PlanAction) -> bool {
    matches!(
        action,
        PlanAction::CopyToRight | PlanAction::CopyToLeft | PlanAction::DeleteLeft | PlanAction::DeleteRight
    )
}

// ── A person's picks across modes ────────────────────────────────────

/// Plans `pairs` for `mode` (as [`plan`]) and puts back every row the person
/// changed: what the Mode control's switch does. A change is put back as it was,
/// with no cascade (its cascade already landed). Compare-only keeps none: nothing
/// runs there, so its plan is the comparison alone.
pub fn replan_keeping_changes(pairs: &mut SyncPairs, mode: SyncMode) {
    let changed: Vec<(ItemId, PlanAction)> = pairs
        .iter()
        .filter(|(_, row)| row.action != row.default_action)
        .map(|(id, row)| (id, row.action))
        .collect();
    plan(pairs, mode);
    if mode == SyncMode::CompareOnly {
        return;
    }
    for (id, action) in changed {
        pairs.get_mut(id).action = action;
    }
}

/// How the person's changes break `mode`'s promise, counted. `None` while they
/// keep it (the mode's own plan always does). Typed, so the frontend words it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct ModeDeviation {
    /// The mode whose promise no longer holds.
    pub mode: SyncMode,
    /// In both ways and update, the entries the person's changes remove: deletes,
    /// and copies that replace an entry of another kind.
    pub removes: u64,
    /// In update, the person's copies to the left (the left changes too).
    pub copies_to_left: u64,
    /// In a mirror, the rows the person changed so that the right won't be an
    /// exact copy of the left: a skip of a copy or a delete, any write to the left,
    /// a delete of an entry the left has.
    pub unmirrored: u64,
}

/// How the person's changes (the rows whose `action` isn't their
/// `default_action`) break `mode`'s promise; `None` while they keep it. A change
/// that writes nothing where the plan wrote nothing either (a skip of an
/// undecided row) breaks nothing.
pub(crate) fn deviation(pairs: &SyncPairs, mode: SyncMode) -> Option<ModeDeviation> {
    let mut out = ModeDeviation {
        mode,
        removes: 0,
        copies_to_left: 0,
        unmirrored: 0,
    };
    for (_, row) in pairs.iter().filter(|(_, row)| row.action != row.default_action) {
        let action = row.action;
        let removes = matches!(action, PlanAction::DeleteLeft | PlanAction::DeleteRight)
            || (row.verdict == Verdict::TypeConflict && is_copy(action));
        match mode {
            SyncMode::CompareOnly => {}
            SyncMode::BothWays => out.removes += u64::from(removes),
            SyncMode::UpdateRight => {
                out.removes += u64::from(removes);
                out.copies_to_left += u64::from(action == PlanAction::CopyToLeft);
            }
            SyncMode::MirrorRight => {
                let unlike = match action {
                    PlanAction::CopyToRight => row.left.is_none(),
                    PlanAction::DeleteRight => row.left.is_some(),
                    _ => writes(action) || writes(row.default_action),
                };
                out.unmirrored += u64::from(unlike);
            }
        }
    }
    (out.removes + out.copies_to_left + out.unmirrored > 0).then_some(out)
}

/// What a click on `item`'s arrow cycles through: every action the row allows a
/// person to pick, whatever the mode's promise, starting from the row's own
/// action, then in the order: the plan's own word (nothing, not decided), copy to
/// the right, copy to the left, delete on the right, delete on the left, skip. Its
/// default is always in (picking it resets the row). Compare-only offers only the
/// row's own action: nothing runs there.
///
/// Narrower than what [`set_action`] takes, on purpose: an equal file offers
/// nothing, and an unknown or pending row only a skip; the keys still reach the
/// rest.
pub fn choices(pairs: &SyncPairs, mode: SyncMode, item: ItemId) -> Vec<PlanAction> {
    let row = pairs.get(item);
    if mode == SyncMode::CompareOnly {
        return vec![row.action];
    }
    const ALL: [PlanAction; 5] = [
        PlanAction::CopyToRight,
        PlanAction::CopyToLeft,
        PlanAction::DeleteRight,
        PlanAction::DeleteLeft,
        PlanAction::Skip,
    ];
    let offered: &[PlanAction] = match row.verdict {
        Verdict::Equal if !has_rows_under(pairs, item) => &[],
        Verdict::Unknown | Verdict::ContentPending => &[PlanAction::Skip],
        _ => &ALL,
    };
    let mut out = Vec::with_capacity(6);
    if matches!(row.default_action, PlanAction::Nothing | PlanAction::Undecided) {
        out.push(row.default_action);
    }
    for action in ALL {
        if action == row.default_action || (offered.contains(&action) && row_allows(row, action).is_ok()) {
            out.push(action);
        }
    }
    let at = match out.iter().position(|&a| a == row.action) {
        Some(at) => at,
        None => {
            out.insert(0, row.action);
            0
        }
    };
    out.rotate_left(at);
    out
}

/// Whether a row sits under `item` (a folder with entries listed).
fn has_rows_under(pairs: &SyncPairs, item: ItemId) -> bool {
    ItemId::from_index(item.index() + 1)
        .is_some_and(|next| next.index() < pairs.item_count() && pairs.get(next).parent == Some(item))
}

/// A copy over a subtree: each row with an entry to copy takes it; under a type
/// conflict the copy replaces, the other side's rows are deleted with it.
fn cascade_copy(pairs: &mut SyncPairs, item: ItemId, subtree: &[ItemId], action: PlanAction) {
    let (from, to) = copy_sides(action);
    let delete_target = delete_on(to);
    // Whether each row sits under (or is) a conflict the copy replaces, by offset
    // from `item`.
    let mut replaced = Vec::with_capacity(subtree.len() + 1);
    replaced.push(pairs.get(item).verdict == Verdict::TypeConflict);
    for &id in subtree {
        let row = pairs.get_mut(id);
        let above = row.parent.is_some_and(|parent| replaced[parent.index() - item.index()]);
        let mut here = above;
        if row.verdict != Verdict::Unknown && row.verdict != Verdict::Equal {
            if entry(row, from).is_some() {
                row.action = action;
                here |= row.verdict == Verdict::TypeConflict;
            } else if above && row_allows(row, delete_target).is_ok() {
                row.action = delete_target;
            }
        }
        replaced.push(here);
    }
}

/// The folders above `item` a copy must set too, nearest first: each one the
/// target lacks (or holds as another kind, which the copy replaces), so the copy
/// has a folder to land in.
fn ancestors_to_pull(pairs: &SyncPairs, item: ItemId, action: PlanAction) -> Vec<ItemId> {
    let (from, to) = copy_sides(action);
    let mut pulls = Vec::new();
    let mut next = pairs.get(item).parent;
    while let Some(id) = next {
        let row = pairs.get(id);
        let lands = entry(row, to).is_none() || row.verdict == Verdict::TypeConflict;
        if !lands || entry(row, from).is_none() {
            break;
        }
        pulls.push(id);
        next = row.parent;
    }
    pulls
}

/// The rows of `item`'s subtree, in order: the contiguous run after it whose
/// parents are `item` or later rows.
fn subtree(pairs: &SyncPairs, item: ItemId) -> Vec<ItemId> {
    pairs
        .iter()
        .skip(item.index() + 1)
        .take_while(|(_, row)| row.parent.is_some_and(|parent| parent >= item))
        .map(|(id, _)| id)
        .collect()
}

fn is_copy(action: PlanAction) -> bool {
    matches!(action, PlanAction::CopyToRight | PlanAction::CopyToLeft)
}

/// A copy's (source, target) sides.
fn copy_sides(action: PlanAction) -> (SyncSide, SyncSide) {
    if action == PlanAction::CopyToLeft {
        (SyncSide::Right, SyncSide::Left)
    } else {
        (SyncSide::Left, SyncSide::Right)
    }
}

fn delete_on(side: SyncSide) -> PlanAction {
    match side {
        SyncSide::Left => PlanAction::DeleteLeft,
        SyncSide::Right => PlanAction::DeleteRight,
    }
}

fn entry(row: &SyncItem, side: SyncSide) -> Option<NodeId> {
    match side {
        SyncSide::Left => row.left,
        SyncSide::Right => row.right,
    }
}

/// Whether `item`'s COPY covers its entry as ONE item: a single recursive copy of
/// a folder, instead of one per row. True for a file row that copies. For a
/// folder: the copy lands where the target has nothing (or replaces another kind),
/// every row below carries the same action (a replaced folder's rows its delete),
/// and those rows cover every entry the trees hold under it, with no folder the
/// walk left entries out of, so nothing the filter, `include_hidden`, or the junk
/// rule left out rides along. False otherwise: the run then creates the folder and
/// copies per row.
///
/// ❌ Never true for a delete: a run never deletes recursively. It deletes the
/// reviewed files one by one and removes a folder only once it's empty
/// (`DETAILS.md` § "A run never deletes recursively").
pub fn acts_whole(pairs: &SyncPairs, left: &SyncTree, right: &SyncTree, item: ItemId) -> bool {
    let row = pairs.get(item);
    let tree = |side: SyncSide| if side == SyncSide::Left { left } else { right };
    let (acted, replaced) = match row.action {
        PlanAction::CopyToRight | PlanAction::CopyToLeft => {
            let (from, to) = copy_sides(row.action);
            if entry(row, to).is_some() && row.verdict != Verdict::TypeConflict {
                return false;
            }
            (from, entry(row, to).map(|_| to))
        }
        _ => return false,
    };
    let Some(node) = entry(row, acted) else {
        return false;
    };
    let rows = subtree(pairs, item);
    let replaced_delete = replaced.map(delete_on);
    if !rows.iter().all(|&id| {
        let action = pairs.get(id).action;
        action == row.action || Some(action) == replaced_delete
    }) {
        return false;
    }
    let covers = |side: SyncSide, node: NodeId| {
        let listed = rows.iter().filter(|&&id| entry(pairs.get(id), side).is_some()).count();
        descendants(tree(side), node) == Some(listed)
    };
    covers(acted, node) && replaced.is_none_or(|side| entry(row, side).is_some_and(|n| covers(side, n)))
}

/// How many entries `tree` holds under `node`; `None` when a folder in there
/// wasn't read, or held entries the walk left out (its count is unknown).
fn descendants(tree: &SyncTree, node: NodeId) -> Option<usize> {
    if tree.node(node).kind != NodeKind::Dir {
        return Some(0);
    }
    let mut count = 0;
    let mut stack = vec![node];
    while let Some(dir) = stack.pop() {
        if tree.child_state(dir) != crate::model::ChildState::Read || tree.left_out(dir) {
            return None;
        }
        for child in tree.children(dir) {
            count += 1;
            if tree.node(child).kind == NodeKind::Dir {
                stack.push(child);
            }
        }
    }
    Some(count)
}

// ── The confirmation's numbers ───────────────────────────────────────

/// One group of the confirmation: how many files (and symlinks), folders, and
/// bytes it moves or removes.
// DEFAULT-OK: an empty group is what a plan with nothing of that kind earns.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct SummaryGroup {
    /// Files and symlinks.
    pub files: u64,
    /// Folders.
    pub folders: u64,
    /// The files' bytes, where known.
    pub bytes: u64,
}

/// What a plan does, grouped for the confirmation step. Each row with a copy or a
/// delete counts in exactly one group.
// DEFAULT-OK: all-empty groups are what an empty plan earns.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct SyncSummary {
    /// Copies that replace a NEWER target (the verdict or, for a pair that
    /// differs by size or content, the times said the target was newer). Shown
    /// first.
    pub older_overwrites_newer: SummaryGroup,
    /// Copies that replace a target that isn't newer, or one of another kind.
    pub overwrites: SummaryGroup,
    /// Copies to the right where it has nothing.
    pub copies_to_right: SummaryGroup,
    /// Copies to the left where it has nothing.
    pub copies_to_left: SummaryGroup,
    /// Deletes on the left that go to its trash.
    pub trash_left: SummaryGroup,
    /// Deletes on the right that go to its trash.
    pub trash_right: SummaryGroup,
    /// Deletes on the left with no trash to go to.
    pub permanent_left: SummaryGroup,
    /// Deletes on the right with no trash to go to.
    pub permanent_right: SummaryGroup,
    /// Rows the plan couldn't choose for, which the run leaves alone.
    pub undecided: u64,
}

/// Groups `pairs`' actions for the confirmation. `left_has_trash` and
/// `right_has_trash` are the host's (`Volume::has_trash`).
pub fn summarize(
    pairs: &SyncPairs,
    left: &SyncTree,
    right: &SyncTree,
    left_has_trash: bool,
    right_has_trash: bool,
) -> SyncSummary {
    let mut summary = SyncSummary::default();
    for (_, row) in pairs.iter() {
        let node = |side: SyncSide| {
            let tree = if side == SyncSide::Left { left } else { right };
            entry(row, side).map(|id| tree.node(id))
        };
        let group = match row.action {
            PlanAction::Undecided => {
                summary.undecided += 1;
                None
            }
            PlanAction::CopyToRight | PlanAction::CopyToLeft => {
                let (from, to) = copy_sides(row.action);
                let target_newer = row.target_is_newer(to);
                let group = match (node(to).is_some(), target_newer, to) {
                    (true, true, _) => &mut summary.older_overwrites_newer,
                    (true, false, _) => &mut summary.overwrites,
                    (false, _, SyncSide::Right) => &mut summary.copies_to_right,
                    (false, _, SyncSide::Left) => &mut summary.copies_to_left,
                };
                Some((group, node(from)))
            }
            PlanAction::DeleteLeft => {
                let group = if left_has_trash {
                    &mut summary.trash_left
                } else {
                    &mut summary.permanent_left
                };
                Some((group, node(SyncSide::Left)))
            }
            PlanAction::DeleteRight => {
                let group = if right_has_trash {
                    &mut summary.trash_right
                } else {
                    &mut summary.permanent_right
                };
                Some((group, node(SyncSide::Right)))
            }
            PlanAction::Nothing | PlanAction::Skip => None,
        };
        if let Some((group, Some(node))) = group {
            if node.kind == NodeKind::Dir {
                group.folders += 1;
            } else {
                group.files += 1;
                group.bytes = group.bytes.saturating_add(node.size.unwrap_or(0));
            }
        }
    }
    summary
}
