//! Clause 6, "the archive is torn": every archive file that read whole before
//! the step either holds its old bytes or reads whole after it, and a zip edit
//! that completed left exactly the entries it asked for. A step that rewrites
//! an archive never leaves its name empty or holding a part
//! (`archive_edit/CLAUDE.md`: the original keeps its bytes until the swap).

use std::collections::{BTreeMap, BTreeSet};

use super::super::snapshot::{ARCHIVE_MARK, NameClass, Node, Snapshot, entry_path, is_at_or_under, name_class};
use super::plan::parent;
use super::{ARCHIVE_TORN, Ctx, Leniency, Outcome, StepAct, ZipChange, describe, rewritten, scene};

/// Asserts clause 6 over every archive `before` expanded. `destroyed` is what
/// the step authorized destroying: an archive replaced or removed as a FILE
/// (a delete, an Overwrite, an outside writer) answers to clause 1, not here.
pub(super) fn assert_archives_whole(
    before: &Snapshot,
    after: &Snapshot,
    act: &StepAct,
    outcome: Outcome<'_>,
    destroyed: &BTreeSet<(String, String)>,
    leniency: &Leniency,
    ctx: &Ctx<'_>,
) {
    for (volume, archive) in before.archives() {
        let rewrites = rewritten(act) == Some((volume.as_str(), archive.as_str()));
        if after.is_expanded(&volume, &archive) {
            if let StepAct::ZipEdit { change, .. } = act
                && rewrites
            {
                let complete = matches!(outcome, Outcome::Complete(_));
                assert_edit_whole(before, after, &volume, &archive, change, complete, ctx);
            }
            continue;
        }
        let now = after.get(&volume, &archive);
        let unchanged = now.and_then(Node::bytes) == before.get(&volume, &archive).and_then(Node::bytes);
        // Gone, or something else, by the person's leave or by a move that
        // carried it (clauses 1 and 5 judge those): only an edit owes its name.
        let let_go = !rewrites && (now.is_none() || destroyed.contains(&(volume.clone(), archive.clone())));
        // A swap through an aside whose share went away and stayed away gives up
        // with the original whole at its aside, recorded for the share's return
        // (`archive_edit/DETAILS.md` § "Remote edit: the data-safety contract":
        // "an aside swap keeps the original whole at its aside").
        let old = before.get(&volume, &archive).and_then(Node::bytes);
        let aside_holds_it = now.is_none()
            && leniency.sessions_gone.contains(&volume)
            && after.entries(&volume).any(|(path, node)| {
                parent(path) == parent(&archive) && name_class(path) == NameClass::Scratch && node.bytes() == old
            });
        assert!(
            unchanged || let_go || aside_holds_it,
            "{ARCHIVE_TORN}: {volume}:{archive} read whole before the step and now holds {}\n  after:{}",
            describe(now),
            scene(after, ctx)
        );
    }
}

/// A zip edit's archive holds the old entries with exactly its change, once
/// it completed; before that, either the old entries or the changed ones,
/// never a state in between.
fn assert_edit_whole(
    before: &Snapshot,
    after: &Snapshot,
    volume: &str,
    archive: &str,
    change: &ZipChange,
    complete: bool,
    ctx: &Ctx<'_>,
) {
    let root = entry_path(archive, "");
    let held = |snapshot: &Snapshot| -> BTreeMap<String, Option<Vec<u8>>> {
        snapshot
            .under(volume, &root)
            .filter(|(path, _)| *path != root)
            .map(|(path, node)| (path.to_owned(), node.bytes().map(<[u8]>::to_vec)))
            .collect()
    };
    let old = held(before);
    let mut expected = old.clone();
    match change {
        ZipChange::Delete(targets) => {
            expected.retain(|path, _| !targets.iter().any(|target| is_at_or_under(path, target)))
        }
        ZipChange::Rename { from, to } => {
            let moved: Vec<(String, Option<Vec<u8>>)> = expected
                .iter()
                .filter(|(path, _)| is_at_or_under(path, from))
                .map(|(path, bytes)| (format!("{to}{}", &path[from.len()..]), bytes.clone()))
                .collect();
            expected.retain(|path, _| !is_at_or_under(path, from));
            expected.extend(moved);
        }
        ZipChange::Mkdir(path) => {
            expected.insert(path.clone(), None);
        }
    }
    let now = held(after);
    assert!(
        now == expected || (!complete && now == old),
        "{ARCHIVE_TORN}: the {change:?} in {volume}:{archive} (completed: {complete}) left the archive holding {:?} where it should hold {:?}\n  after:{}",
        now.keys()
            .map(|path| path.trim_start_matches(&format!("{archive}{ARCHIVE_MARK}")))
            .collect::<Vec<_>>(),
        expected
            .keys()
            .map(|path| path.trim_start_matches(&format!("{archive}{ARCHIVE_MARK}")))
            .collect::<Vec<_>>(),
        scene(after, ctx)
    );
}
