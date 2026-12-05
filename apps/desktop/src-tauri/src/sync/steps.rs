//! The reviewed plan as the write engine's `SyncRun`: one step per item the run
//! acts on, each bound to what the comparison saw.
//!
//! - **A folder's copy or delete is ONE recursive step only when `plan::acts_whole`
//!   says so**; otherwise its rows act one by one (a copy's folders are made by the
//!   copy engine as files land in them; a delete leaves the folder standing).
//! - **A copy onto an entry of the same kind overwrites** (`overwrite: true`); onto
//!   nothing it doesn't. A type replacement is two steps, a delete of the old entry
//!   and a copy expecting the place empty, and a copy whose replacement can't be
//!   whole (a file onto a folder the person kept part of) is held back.
//! - **Targets are bound to the walked node** (`TargetExpectation` in the walk's
//!   units: bytes and whole seconds, what `get_metadata` answers too).
//! - **Sources are bound to what the person reviewed** ([`bind_sources`]): on a
//!   volume with a local path, a fresh stat (the engine's `Local` fingerprint needs
//!   the file's id and nanosecond time, which a listing doesn't carry), held to the
//!   walked node; a copy whose source changed or left since the comparison is left
//!   out, with its replacement delete. Elsewhere the fingerprint is the walked node
//!   itself (`Remote`, the same fields `read_remote` reads), so the engine's own
//!   re-check compares against the review, at no extra round trip per file.
//! - Deletes go per side: to the trash, for good, or set aside into the run's dated
//!   folder (`.cmdr-sync/deleted/<YYYY-MM-DD HHmmss>`), which the comparison never
//!   acts on (`reserve_set_aside`).
//!
//! Why: `DETAILS.md` § "From plan to run".

use cmdr_fs::app_path::{AppName, AppPathBuf, RelativeAppPath};
use cmdr_fs::name_fold::normalize_for_comparison;
use cmdr_operations::{
    LocalContent, RemoteContent, SourceFingerprint, SyncDeleteHow, SyncSide as EngineSide, SyncStep, TargetExpectation,
};
use cmdr_sync::model::{ItemId, NodeId, NodeKind, PlanAction, SyncNode, SyncPairs, SyncSide, SyncTree, Verdict};
use cmdr_sync::plan::acts_whole;
use tokio_util::sync::CancellationToken;

use super::facts::Side;
use super::wire::{SyncDeleteRoutes, SyncDeleteVia};

/// The folder under each root a sync keeps set-aside deletes in, and never acts on.
pub(crate) const SET_ASIDE_ROOT: &str = ".cmdr-sync";

/// Where a run's set-aside deletes go under `SET_ASIDE_ROOT`.
const SET_ASIDE_DELETED: &str = "deleted";

/// What a copy's source was when the comparison saw it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Seen {
    pub kind: NodeKind,
    pub size: Option<u64>,
    pub mtime: Option<u64>,
}

/// A delete, before it's a step.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct DeleteDraft {
    pub side: SyncSide,
    pub rel_path: String,
    pub target: TargetExpectation,
    pub size_hint: Option<u64>,
}

/// A copy, before its source is bound.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct CopyDraft {
    pub from: SyncSide,
    pub rel_path: String,
    pub overwrite: bool,
    pub seen: Seen,
    pub target: TargetExpectation,
    pub size_hint: Option<u64>,
    /// The delete of the other kind's entry this copy replaces: it goes only with
    /// the copy.
    pub replaces: Option<DeleteDraft>,
}

/// The plan as drafts, before the sources are bound.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct Drafts {
    pub copies: Vec<CopyDraft>,
    pub deletes: Vec<DeleteDraft>,
    /// Copies that can't land: a file onto a folder whose replacement isn't whole.
    pub held_back: u32,
}

impl Drafts {
    pub(crate) fn is_empty(&self) -> bool {
        self.copies.is_empty() && self.deletes.is_empty()
    }
}

/// Sets every row at or under a root-level `.cmdr-sync` folder to `Nothing`, plan
/// and action both: the set-aside folder is the run's own, and a mirror would
/// otherwise delete it (or move it into itself).
pub(crate) fn reserve_set_aside(pairs: &mut SyncPairs, left: &SyncTree, right: &SyncTree) {
    let reserved: Vec<ItemId> = reserved_rows(pairs, left, right);
    for id in reserved {
        let row = pairs.get_mut(id);
        row.default_action = PlanAction::Nothing;
        row.action = PlanAction::Nothing;
    }
}

/// Whether `item` is at or under a root-level `.cmdr-sync` folder.
pub(crate) fn is_reserved(pairs: &SyncPairs, left: &SyncTree, right: &SyncTree, item: ItemId) -> bool {
    let mut top = item;
    while let Some(parent) = pairs.get(top).parent {
        top = parent;
    }
    is_set_aside_root(pairs, left, right, top)
}

fn is_set_aside_root(pairs: &SyncPairs, left: &SyncTree, right: &SyncTree, id: ItemId) -> bool {
    let row = pairs.get(id);
    let named = |tree: &SyncTree, node: Option<NodeId>| {
        node.is_some_and(|n| {
            let node = tree.node(n);
            node.kind == NodeKind::Dir && node.name == SET_ASIDE_ROOT
        })
    };
    row.parent.is_none() && (named(left, row.left) || named(right, row.right))
}

fn reserved_rows(pairs: &SyncPairs, left: &SyncTree, right: &SyncTree) -> Vec<ItemId> {
    let mut reserved = Vec::new();
    let mut inside: Option<ItemId> = None;
    for (id, row) in pairs.iter() {
        if row.parent.is_none() {
            inside = is_set_aside_root(pairs, left, right, id).then_some(id);
        }
        if inside.is_some() {
            reserved.push(id);
        }
    }
    reserved
}

/// The plan's rows as drafts: one per item the run acts on, a whole folder as one.
pub(crate) fn draft(pairs: &SyncPairs, left: &SyncTree, right: &SyncTree) -> Drafts {
    let trees = Trees { left, right };
    let mut drafts = Drafts::default();
    let rows: Vec<ItemId> = pairs.iter().map(|(id, _)| id).collect();
    // Rows below this index belong to a subtree already acted on whole.
    let mut skip_until = 0usize;
    for id in rows {
        if id.index() < skip_until {
            continue;
        }
        let row = *pairs.get(id);
        let acted_whole = match row.action {
            PlanAction::CopyToRight | PlanAction::CopyToLeft => {
                let from = if row.action == PlanAction::CopyToRight {
                    SyncSide::Left
                } else {
                    SyncSide::Right
                };
                draft_copy(&mut drafts, &trees, pairs, id, from)
            }
            PlanAction::DeleteLeft | PlanAction::DeleteRight => {
                let side = if row.action == PlanAction::DeleteLeft {
                    SyncSide::Left
                } else {
                    SyncSide::Right
                };
                draft_delete(&mut drafts, &trees, pairs, id, side)
            }
            PlanAction::Nothing | PlanAction::Skip | PlanAction::Undecided => false,
        };
        if acted_whole {
            skip_until = subtree_end(pairs, id);
        }
    }
    drafts
}

struct Trees<'a> {
    left: &'a SyncTree,
    right: &'a SyncTree,
}

impl Trees<'_> {
    fn of(&self, side: SyncSide) -> &SyncTree {
        match side {
            SyncSide::Left => self.left,
            SyncSide::Right => self.right,
        }
    }
}

fn node_of(row: &cmdr_sync::model::SyncItem, side: SyncSide) -> Option<NodeId> {
    match side {
        SyncSide::Left => row.left,
        SyncSide::Right => row.right,
    }
}

fn other(side: SyncSide) -> SyncSide {
    match side {
        SyncSide::Left => SyncSide::Right,
        SyncSide::Right => SyncSide::Left,
    }
}

/// Drafts a copy row; answers whether it covered the row's subtree.
fn draft_copy(drafts: &mut Drafts, trees: &Trees<'_>, pairs: &SyncPairs, id: ItemId, from: SyncSide) -> bool {
    let row = *pairs.get(id);
    let to = other(from);
    let Some(source) = node_of(&row, from) else {
        return false;
    };
    let Some(source_rel) = rel_path(trees.of(from), source) else {
        return false;
    };
    let source_node = trees.of(from).node(source);
    let target = node_of(&row, to).map(|n| (n, trees.of(to).node(n)));
    let whole = acts_whole(pairs, trees.left, trees.right, id);
    let replaces = |n: NodeId, node: &SyncNode| {
        rel_path(trees.of(to), n).map(|rel_path| DeleteDraft {
            side: to,
            rel_path,
            target: expectation(node),
            size_hint: node.size,
        })
    };
    let copy = |overwrite: bool, target: TargetExpectation, replaces: Option<DeleteDraft>| CopyDraft {
        from,
        rel_path: source_rel.clone(),
        overwrite,
        seen: Seen {
            kind: source_node.kind,
            size: source_node.size,
            mtime: source_node.mtime,
        },
        target,
        size_hint: source_node.size,
        replaces,
    };
    match target {
        // Nothing there: a folder copies whole when its rows all copy, else its rows land one by one.
        None => {
            if source_node.kind != NodeKind::Dir || whole {
                drafts.copies.push(copy(false, TargetExpectation::Absent, None));
                return true;
            }
            false
        }
        Some((_, target_node)) if target_node.kind == source_node.kind => {
            // Two folders: their rows carry the copy. Two files (or links): an overwrite.
            if source_node.kind != NodeKind::Dir {
                drafts.copies.push(copy(true, expectation(target_node), None));
            }
            false
        }
        Some((target_id, target_node)) => {
            // A type replacement: delete the other kind's entry, then copy into the empty place.
            if whole {
                let delete = replaces(target_id, target_node);
                if delete.is_some() {
                    drafts.copies.push(copy(false, TargetExpectation::Absent, delete));
                }
                return true;
            }
            if source_node.kind == NodeKind::Dir {
                // The folder copies row by row; the file in its way goes first.
                if let Some(delete) = replaces(target_id, target_node) {
                    drafts.deletes.push(delete);
                }
            } else {
                // A file can't land on a folder the person kept part of.
                drafts.held_back += 1;
            }
            false
        }
    }
}

/// Drafts a delete row; answers whether it covered the row's subtree.
fn draft_delete(drafts: &mut Drafts, trees: &Trees<'_>, pairs: &SyncPairs, id: ItemId, side: SyncSide) -> bool {
    let row = *pairs.get(id);
    let Some(node_id) = node_of(&row, side) else {
        return false;
    };
    let node = trees.of(side).node(node_id);
    if node.kind == NodeKind::Dir && !acts_whole(pairs, trees.left, trees.right, id) {
        // Its rows delete one by one; the folder stays.
        return false;
    }
    if row.verdict == Verdict::Unknown {
        return false;
    }
    let Some(delete_rel) = rel_path(trees.of(side), node_id) else {
        return false;
    };
    drafts.deletes.push(DeleteDraft {
        side,
        rel_path: delete_rel,
        target: expectation(node),
        size_hint: node.size,
    });
    true
}

/// `node`'s path under its root, as plain app names joined by `/`. `None` for a
/// name that isn't one plain name (the walk never keeps one).
pub(crate) fn rel_path(tree: &SyncTree, node: NodeId) -> Option<String> {
    let mut names = Vec::new();
    let mut next = Some(node);
    while let Some(id) = next {
        if id == tree.root() {
            break;
        }
        let name = AppName::from_listed_text(&tree.node(id).name).ok()?;
        names.push(name.as_str().to_string());
        next = tree.parent(id);
    }
    names.reverse();
    let joined = names.join("/");
    RelativeAppPath::new(&joined).ok().filter(|rel| !rel.is_empty())?;
    Some(joined)
}

/// What a walked node promises its place still holds.
fn expectation(node: &SyncNode) -> TargetExpectation {
    match node.kind {
        NodeKind::Dir => TargetExpectation::Directory,
        NodeKind::File | NodeKind::Symlink => TargetExpectation::File {
            size: node.size,
            modified: node.mtime.and_then(|secs| i64::try_from(secs).ok()),
        },
    }
}

/// One past the last row of `id`'s subtree (rows are in pre-order).
fn subtree_end(pairs: &SyncPairs, id: ItemId) -> usize {
    pairs
        .iter()
        .skip(id.index() + 1)
        .find(|(_, row)| !row.parent.is_some_and(|parent| parent >= id))
        .map_or(pairs.item_count(), |(next, _)| next.index())
}

/// The run's set-aside folder, under each root: `.cmdr-sync/deleted/<stamp>`.
pub(crate) fn set_aside_folder(stamp: &str) -> String {
    format!("{SET_ASIDE_ROOT}/{SET_ASIDE_DELETED}/{stamp}")
}

/// The dated folder's name for a run starting at `now`, at the machine's `offset`:
/// `YYYY-MM-DD HHmmss`, which sorts and reads, and every filesystem takes (no `:`).
pub(crate) fn set_aside_stamp(now: jiff::Timestamp, offset: jiff::tz::Offset) -> String {
    offset.to_datetime(now).strftime("%Y-%m-%d %H%M%S").to_string()
}

/// The engine's delete route for `via`, with the run's set-aside folder.
fn delete_how(via: SyncDeleteVia, aside_folder: &str) -> SyncDeleteHow {
    match via {
        SyncDeleteVia::Trash => SyncDeleteHow::Trash,
        SyncDeleteVia::Permanent => SyncDeleteHow::Permanent,
        SyncDeleteVia::KeepInDatedFolder => SyncDeleteHow::MoveAside {
            folder_rel_path: aside_folder.to_string(),
        },
    }
}

fn engine_side(side: SyncSide) -> EngineSide {
    match side {
        SyncSide::Left => EngineSide::Left,
        SyncSide::Right => EngineSide::Right,
    }
}

fn delete_step(delete: DeleteDraft, routes: &SyncDeleteRoutes, aside_folder: &str) -> SyncStep {
    SyncStep::Delete {
        side: engine_side(delete.side),
        how: delete_how(routes.of(delete.side), aside_folder),
        rel_path: delete.rel_path,
        target: delete.target,
        size_hint: delete.size_hint,
    }
}

/// The run's steps: every delete, and every copy whose source still is what the
/// comparison saw (with its replacement delete). Answers the steps and how many
/// copies were left out. `None` when `cancel` fired.
pub(crate) async fn bind_sources(
    drafts: Drafts,
    left: &Side,
    right: &Side,
    routes: SyncDeleteRoutes,
    aside_folder: &str,
    runtime: &cmdr_fs::rt::Runtime,
    cancel: &CancellationToken,
) -> Option<(Vec<SyncStep>, u32)> {
    let mut steps: Vec<SyncStep> = drafts
        .deletes
        .into_iter()
        .map(|delete| delete_step(delete, &routes, aside_folder))
        .collect();
    let mut left_out = 0u32;
    let (local, remote): (Vec<CopyDraft>, Vec<CopyDraft>) = drafts
        .copies
        .into_iter()
        .partition(|copy| side_of(copy.from, left, right).volume.local_path().is_some());
    for copy in remote {
        let side = side_of(copy.from, left, right);
        match remote_fingerprint(side, &copy) {
            Some(source) => push_copy(&mut steps, copy, source, &routes, aside_folder),
            None => left_out += 1,
        }
    }
    if !local.is_empty() {
        // A stat per source on the blocking pool, Cancel checked between them. A dead
        // mount blocks one stat; Cancel then detaches the batch instead of waiting it out.
        let roots = (left.root.clone(), right.root.clone());
        let stop = cancel.clone();
        let batch = runtime.spawn_blocking(move || {
            let mut bound = Vec::with_capacity(local.len());
            for copy in local {
                if stop.is_cancelled() {
                    return None;
                }
                let root = match copy.from {
                    SyncSide::Left => &roots.0,
                    SyncSide::Right => &roots.1,
                };
                let source = local_fingerprint(root, &copy);
                bound.push((copy, source));
            }
            Some(bound)
        });
        let bound = tokio::select! {
            biased;
            () = cancel.cancelled() => return None,
            joined = batch => joined.ok().flatten()?,
        };
        for (copy, source) in bound {
            match source {
                Some(source) => push_copy(&mut steps, copy, source, &routes, aside_folder),
                None => left_out += 1,
            }
        }
    }
    Some((steps, left_out))
}

fn side_of<'a>(side: SyncSide, left: &'a Side, right: &'a Side) -> &'a Side {
    match side {
        SyncSide::Left => left,
        SyncSide::Right => right,
    }
}

fn push_copy(
    steps: &mut Vec<SyncStep>,
    copy: CopyDraft,
    source: SourceFingerprint,
    routes: &SyncDeleteRoutes,
    aside_folder: &str,
) {
    if let Some(delete) = copy.replaces {
        steps.push(delete_step(delete, routes, aside_folder));
    }
    steps.push(SyncStep::Copy {
        from: engine_side(copy.from),
        rel_path: copy.rel_path,
        overwrite: copy.overwrite,
        source,
        target: copy.target,
        size_hint: copy.size_hint,
    });
}

/// `rel_path` (plain names joined by `/`) under `root`.
pub(crate) fn joined(root: &AppPathBuf, rel_path: &str) -> Option<AppPathBuf> {
    root.join_relative(RelativeAppPath::new(rel_path).ok()?).ok()
}

/// A fresh stat of a local source, held to what the comparison saw: `None` when it
/// changed, left, or can't be read.
fn local_fingerprint(root: &AppPathBuf, copy: &CopyDraft) -> Option<SourceFingerprint> {
    let native = joined(root, &copy.rel_path)?.to_native().ok()?;
    let fingerprint = SourceFingerprint::read_local(&native).ok()?;
    still_as_seen(&fingerprint, copy.seen).then_some(fingerprint)
}

/// Whether a fresh local fingerprint is the entry the walk saw, in the walk's units.
fn still_as_seen(fingerprint: &SourceFingerprint, seen: Seen) -> bool {
    let SourceFingerprint::Local { content, .. } = fingerprint else {
        return false;
    };
    match (content, seen.kind) {
        (LocalContent::Directory, NodeKind::Dir) => true,
        (LocalContent::File { size, modified_nanos }, NodeKind::File | NodeKind::Symlink) => {
            let size_holds = seen.size.is_none_or(|seen| seen == *size);
            let time_holds = seen
                .mtime
                .is_none_or(|seen| modified_nanos.is_some_and(|nanos| nanos / 1_000_000_000 == u128::from(seen)));
            size_holds && time_holds
        }
        _ => false,
    }
}

/// The walked node as the engine's `Remote` fingerprint: what `read_remote` reads
/// (`get_metadata`'s size and seconds, the normalized full path), so the engine's
/// re-check holds the source to the review. `None` for a path that won't join.
fn remote_fingerprint(side: &Side, copy: &CopyDraft) -> Option<SourceFingerprint> {
    let full = joined(&side.root, &copy.rel_path)?;
    let content = match copy.seen.kind {
        NodeKind::Dir => RemoteContent::Directory,
        NodeKind::File | NodeKind::Symlink => RemoteContent::File {
            size: copy.seen.size,
            modified: copy.seen.mtime.and_then(|secs| i64::try_from(secs).ok()),
        },
    };
    Some(SourceFingerprint::Remote {
        normalized_path: normalize_for_comparison(full.as_str()),
        content,
    })
}
