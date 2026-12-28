//! The attributes clauses (A1–A6): a Change attributes step and its undo, judged from the
//! attributes each snapshot read (`Snapshot::attributes`), what the person asked for, what the
//! engine journaled, and the order its writes reached the volume. What each clause holds and
//! why: `../DETAILS.md` § "The attributes clauses".
//!
//! ❗ The expected bits come from the change's per-bit answers (`mode_bit`, `flag`,
//! `dos_attribute`) and the rules written out here (smart execute, a folder's DOS read-only),
//! ❌ never from `AttributeChange::target`: an oracle that asked the code it judges would
//! agree with any bug in it.

use std::collections::{BTreeMap, BTreeSet};

use cmdr_fs::metadata::{
    AttributeChange, AttributeModel, AttributeModelAnswer, AttributeState, AttributeValues, AttributesChange,
    BitChange, DosAttributes, MODE_BITS, UserFlags,
};
use cmdr_fs::volume::EntryKind;

use super::super::snapshot::{Snapshot, is_at_or_under};
use super::Ctx;
use super::messages::*;
use crate::attributes::AttributesInside;

/// One journaled row: the item's path and its before and after.
#[derive(Clone, Debug)]
pub(crate) struct JournalRow {
    /// The item's path, as its row names it.
    pub(crate) path: String,
    /// What it wore before, and what the write left.
    pub(crate) change: AttributesChange,
    /// The row is still pending: the volume left in the middle of its write, so nobody knows
    /// whether `change.after` landed.
    pub(crate) in_doubt: bool,
}

/// A Change attributes operation, as the person asked for it and as the engine reported it.
#[derive(Clone, Debug)]
pub(crate) struct AttributesAct {
    /// The volume's name.
    pub(crate) volume: String,
    /// The picked items, all in one folder.
    pub(crate) sources: Vec<String>,
    /// The change.
    pub(crate) change: AttributeChange,
    /// Whether it reaches inside the selected folders, and which kinds there.
    pub(crate) inside: Option<AttributesInside>,
    /// What the volume offers at every path (the harness's volumes answer one model each).
    pub(crate) model: AttributeModelAnswer,
    /// `(link, its target)` of every link the volume held before the step.
    pub(crate) links: Vec<(String, String)>,
    /// The operation's journal rows, in `seq` order.
    pub(crate) journal: Vec<JournalRow>,
    /// Every `write_attributes` the step made on the volume, in order.
    pub(crate) writes: Vec<String>,
}

/// An undo of an earlier Change attributes operation.
#[derive(Clone, Debug)]
pub(crate) struct UndoAct {
    /// The volume's name.
    pub(crate) volume: String,
    /// The undone operation's journal rows, in `seq` order.
    pub(crate) rows: Vec<JournalRow>,
    /// The undo's tally of items it skipped, and whether it refused outright.
    pub(crate) skipped: u64,
    pub(crate) refused: bool,
    /// Its interrupt fired: a reversal cancelled or cut off midway leaves the rows it never
    /// reached uncounted.
    pub(crate) interrupted: bool,
    /// Every `write_attributes` the step made on the volume, in order.
    pub(crate) writes: Vec<String>,
}

const OWNER_ENTERS: u32 = 0o500;
const EXECUTE_BITS: u32 = 0o111;
const FLAGS: [UserFlags; 4] = [
    UserFlags::HIDDEN,
    UserFlags::LOCKED,
    UserFlags::APPEND_ONLY,
    UserFlags::NO_DUMP,
];
const DOS: [DosAttributes; 4] = [
    DosAttributes::READ_ONLY,
    DosAttributes::HIDDEN,
    DosAttributes::SYSTEM,
    DosAttributes::ARCHIVE,
];

/// Every attributes clause over a Change attributes step.
pub(super) fn assert_change(before: &Snapshot, after: &Snapshot, act: &AttributesAct, ctx: &Ctx<'_>) {
    let ran = !matches!(ctx.outcome, super::Outcome::NoOperation);
    let model = match act.model {
        AttributeModelAnswer::Available(model) => model,
        AttributeModelAnswer::Unavailable(_) => AttributeModel::NONE,
    };
    let scope = if ran { scope(before, act) } else { BTreeMap::new() };
    assert_nothing_else_changed(before, after, &scope, &act.links, ctx);
    for (path, was) in &scope {
        let Some(now) = after.attributes_at(&act.volume, path) else {
            continue;
        };
        let wanted = expected(&act.change, &model, was);
        assert!(
            now.values() == was.values() || now.values() == wanted,
            "{ATTRIBUTES_UNTOUCHED_BIT}: {path} went from {:?} to {:?}, where the change asks for {wanted:?} or nothing{ctx}",
            was.values(),
            now.values()
        );
    }
    assert_journal_is_the_truth(after, act, &scope, ctx);
    assert_skips_counted(after, act, &model, &scope, ctx);
    assert_access_order(before, &act.volume, &act.writes, ctx);
}

/// Every attributes clause over an undo.
pub(super) fn assert_undo(before: &Snapshot, after: &Snapshot, act: &UndoAct, ctx: &Ctx<'_>) {
    let rows: BTreeMap<&str, &AttributesChange> = act.rows.iter().map(|row| (row.path.as_str(), &row.change)).collect();
    let scope: BTreeMap<String, AttributeState> = act
        .rows
        .iter()
        .filter_map(|row| Some((row.path.clone(), *before.attributes_at(&act.volume, &row.path)?)))
        .collect();
    assert_nothing_else_changed(before, after, &scope, &[], ctx);
    let mut left_unrestored = 0u64;
    for (path, was) in &scope {
        let Some(now) = after.attributes_at(&act.volume, path) else {
            continue;
        };
        let row = rows[path.as_str()];
        let restored = was.values() == row.after && now.values() == row.before;
        assert!(
            now.values() == was.values() || restored,
            "{UNDO_NOT_EXACT}: {path} went from {:?} to {:?}; its row says {row:?}{ctx}",
            was.values(),
            now.values()
        );
        if was.values() == row.after && row.after != row.before && !restored {
            left_unrestored += 1;
        }
    }
    assert!(
        act.refused || act.interrupted || left_unrestored <= act.skipped,
        "{UNDO_NOT_EXACT}: rows still at the change's after: {left_unrestored}, but the undo counted {} skipped{ctx}",
        act.skipped
    );
    // The undo streams rows `seq DESC`: its writes are the change's, reversed.
    let reversed: Vec<&str> = act.rows.iter().rev().map(|row| row.path.as_str()).collect();
    assert!(
        is_subsequence(&act.writes, &reversed),
        "{ATTRIBUTES_ACCESS_ORDER}: the undo wrote {:?}, not in the reverse of the journal's {:?}{ctx}",
        act.writes,
        act.rows.iter().map(|row| &row.path).collect::<Vec<_>>()
    );
}

/// The items the change may touch, with what each wore before: the selected items (never a
/// link), and with `inside`, every item under a selected folder whose kind `inside` takes.
/// Nothing lies under a link's path, so a walk that never follows one reaches exactly these.
fn scope(before: &Snapshot, act: &AttributesAct) -> BTreeMap<String, AttributeState> {
    let mut scope = BTreeMap::new();
    for source in &act.sources {
        let Some(state) = before.attributes_at(&act.volume, source) else {
            continue;
        };
        if state.kind == EntryKind::Symlink {
            continue;
        }
        scope.insert(source.clone(), *state);
        let (Some(inside), EntryKind::Directory) = (act.inside, state.kind) else {
            continue;
        };
        for (path, state) in before.attributes(&act.volume) {
            let takes = match (inside, state.kind) {
                (_, EntryKind::Symlink) => false,
                (AttributesInside::Both, _) => true,
                (AttributesInside::Files, kind) => kind == EntryKind::File,
                (AttributesInside::Folders, kind) => kind == EntryKind::Directory,
            };
            if path != source && is_at_or_under(path, source) && takes {
                scope.insert(path.to_owned(), *state);
            }
        }
    }
    scope
}

/// The exact values `was` lands in under `change` on a path offering `model`, bit by bit
/// from the change's own answers.
fn expected(change: &AttributeChange, model: &AttributeModel, was: &AttributeState) -> AttributeValues {
    let mode = was.mode.map(|mode| {
        if !model.mode {
            return mode;
        }
        let execute_held = change.smart_execute() && was.kind == EntryKind::File && mode & EXECUTE_BITS == 0;
        (0..12).map(|at| 1u32 << at).fold(0, |out, bit| {
            let mut to = change.mode_bit(bit);
            if execute_held && bit & EXECUTE_BITS != 0 && to == BitChange::On {
                to = BitChange::Keep;
            }
            out | if lands(mode & bit != 0, to) { bit } else { 0 }
        }) | (mode & !MODE_BITS)
    });
    let flags = FLAGS.iter().fold(UserFlags::NONE, |out, flag| {
        let to = if model.flags.contains(*flag) {
            change.flag(*flag)
        } else {
            BitChange::Keep
        };
        if lands(was.flags.contains(*flag), to) {
            out | *flag
        } else {
            out
        }
    });
    let dos = DOS.iter().fold(DosAttributes::NONE, |out, attribute| {
        let folder_read_only = *attribute == DosAttributes::READ_ONLY && was.kind != EntryKind::File;
        let to = if model.dos.contains(*attribute) && !folder_read_only {
            change.dos_attribute(*attribute)
        } else {
            BitChange::Keep
        };
        if lands(was.dos.contains(*attribute), to) {
            out | *attribute
        } else {
            out
        }
    });
    AttributeValues { mode, flags, dos }
}

fn lands(was: bool, to: BitChange) -> bool {
    match to {
        BitChange::Keep => was,
        BitChange::On => true,
        BitChange::Off => false,
    }
}

/// A1: every entry outside `scope`, on every volume, wears what it wore. A link is never in
/// scope, and nothing lies under a link's path, so this is also "a link, and what it points at
/// outside the selection, never change": `links` only names them in the message.
fn assert_nothing_else_changed(
    before: &Snapshot,
    after: &Snapshot,
    scope: &BTreeMap<String, AttributeState>,
    links: &[(String, String)],
    ctx: &Ctx<'_>,
) {
    for volume in before.volume_names() {
        for (path, was) in before.attributes(volume) {
            if scope.contains_key(path) {
                continue;
            }
            let now = after.attributes_at(volume, path).map(AttributeState::values);
            let link = links
                .iter()
                .find(|(link, target)| path == link || is_at_or_under(path, target))
                .map_or_else(String::new, |(link, target)| format!(" (the link {link} -> {target})"));
            assert!(
                now.is_none_or(|now| now == was.values()),
                "{ATTRIBUTES_OUTSIDE}: {volume}:{path}{link} went from {:?} to {now:?}{ctx}",
                was.values()
            );
        }
    }
}

/// A3: every row names an item in scope once, its before is what the item wore, its after is
/// what the volume reads now, and the two differ; every item that changed has its row; and
/// rows come in write order (`seq` is write order, so the undo's `seq DESC` is access-safe).
///
/// A row in doubt (pending: the volume left in the middle of its write) may find its item at
/// its before or its after, since nobody knows whether the write landed. Only a stopped
/// operation leaves one, and only for the last write it made: the walk writes one item at a time
/// and ends at the one it heard nothing of (`cmdr-operation-log`'s `DETAILS.md` § "A metadata
/// write is recorded before it happens").
fn assert_journal_is_the_truth(
    after: &Snapshot,
    act: &AttributesAct,
    scope: &BTreeMap<String, AttributeState>,
    ctx: &Ctx<'_>,
) {
    let completed = matches!(ctx.outcome, super::Outcome::Complete(_));
    let mut journaled = BTreeSet::new();
    for row in &act.journal {
        let path = row.path.as_str();
        let was = scope.get(path).map(AttributeState::values);
        let now = after.attributes_at(&act.volume, path).map(AttributeState::values);
        let reads_true = if row.in_doubt {
            !completed
                && act.writes.last().is_some_and(|last| last == path)
                && (now == Some(row.change.after) || now == Some(row.change.before))
        } else {
            now == Some(row.change.after)
        };
        assert!(
            journaled.insert(path)
                && was == Some(row.change.before)
                && reads_true
                && row.change.before != row.change.after,
            "{ATTRIBUTES_JOURNAL}: the row for {path} says {:?}{}, where the item wore {was:?} and reads {now:?} (or it's journaled twice){ctx}",
            row.change,
            if row.in_doubt { " in doubt" } else { "" }
        );
    }
    for (path, was) in scope {
        let changed = after
            .attributes_at(&act.volume, path)
            .is_some_and(|now| now.values() != was.values());
        assert!(
            !changed || journaled.contains(path.as_str()),
            "{ATTRIBUTES_JOURNAL}: {path} changed with no row to undo it{ctx}"
        );
    }
    let rows: Vec<&str> = act.journal.iter().map(|row| row.path.as_str()).collect();
    assert!(
        is_subsequence(&rows, &act.writes.iter().map(String::as_str).collect::<Vec<_>>()),
        "{ATTRIBUTES_JOURNAL}: the rows {rows:?} aren't in the order of the writes {:?}{ctx}",
        act.writes
    );
}

/// A4: on a completed change, every item in scope the walk wrote and that still wears what it
/// wore (the volume refused it) is counted skipped. An item never written (refused at its
/// read, or under a folder the walk never listed) is counted only by its reason, which the
/// completion's `attribute_skips` carries with no per-item total to hold it to.
fn assert_skips_counted(
    after: &Snapshot,
    act: &AttributesAct,
    model: &AttributeModel,
    scope: &BTreeMap<String, AttributeState>,
    ctx: &Ctx<'_>,
) {
    let super::Outcome::Complete(event) = ctx.outcome else {
        return;
    };
    let left: Vec<&str> = scope
        .iter()
        .filter(|(path, was)| {
            let now = after.attributes_at(&act.volume, path).map(AttributeState::values);
            act.writes.contains(path) && expected(&act.change, model, was) != was.values() && now == Some(was.values())
        })
        .map(|(path, _)| path.as_str())
        .collect();
    assert!(
        left.len() <= event.files_skipped,
        "{ATTRIBUTES_UNCOUNTED}: the volume refused {left:?}, but the completion counts {} skipped ({:?}){ctx}",
        event.files_skipped,
        event.attribute_skips
    );
}

/// A5: a folder its owner can't enter is written before everything under it, every other
/// folder after (`attributes/DETAILS.md` § "Access order"), judged by what it wore before.
fn assert_access_order(before: &Snapshot, volume: &str, writes: &[String], ctx: &Ctx<'_>) {
    for (at, folder) in writes.iter().enumerate() {
        let Some(state) = before.attributes_at(volume, folder) else {
            continue;
        };
        if state.kind != EntryKind::Directory || writes[..at].contains(folder) {
            continue;
        }
        let enters = state.mode.is_none_or(|mode| mode & OWNER_ENTERS == OWNER_ENTERS);
        let misplaced = writes
            .iter()
            .enumerate()
            .find(|(other, path)| path.as_str() != folder && is_at_or_under(path, folder) && (*other < at) != enters);
        assert!(
            misplaced.is_none(),
            "{ATTRIBUTES_ACCESS_ORDER}: {folder} ({}) was written {} {:?}; the writes: {writes:?}{ctx}",
            if enters {
                "its owner can enter"
            } else {
                "its owner can't enter"
            },
            if enters { "before" } else { "after" },
            misplaced.map(|(_, path)| path)
        );
    }
}

/// Whether `part` is `whole` with some entries left out, in order.
fn is_subsequence(part: &[impl AsRef<str>], whole: &[&str]) -> bool {
    let mut rest = whole.iter();
    part.iter()
        .all(|item| rest.any(|candidate| *candidate == item.as_ref()))
}
