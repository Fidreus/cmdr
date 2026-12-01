//! A scoped search answers exactly what the whole-volume search answers, filtered to
//! the scope's paths afterward: same rows, same order, same total, same hidden count.
//! Pins the include check's memo (`engine.rs`, `AncestorVerdicts::inside_by_folder`)
//! to the plain ancestor walk it replaced, on a tree whose sibling folders share name
//! prefixes (`/a/b` beside `/a/bc` and `/a/b c`) and whose ids don't follow the tree
//! (a moved folder keeps a low id under a parent created later).

use super::*;
use crate::arena::FixtureRow;
use crate::types::PatternType;

/// Sibling names that share prefixes, so a path-prefix slip (`/a/b` matching
/// `/a/bc`) shows, plus a name the default system tier excludes.
const NAMES: [&str; 7] = ["b", "bc", "b c", "b.d", "node_modules", "B", "bb"];

/// One owned fixture row, before it's borrowed into a [`FixtureRow`].
type OwnedRow = (i64, i64, String, bool, Option<u64>, Option<u64>);

/// A deterministic tree of ~3,000 rows: folders four levels deep, files in every
/// folder, and a few folders re-parented under a folder with a higher id.
fn prefix_tree() -> (SearchIndex, Vec<i64>) {
    let mut rows: Vec<OwnedRow> = vec![(1, 0, String::new(), true, None, None)];
    let mut next_id = 2;
    let mut level = vec![1_i64];
    let mut folders = Vec::new();
    for depth in 0..4 {
        let mut next_level = Vec::new();
        for (p, &parent) in level.iter().enumerate() {
            let fanout = if depth == 0 { 3 } else { 2 + (p + depth) % 4 };
            for k in 0..fanout.min(NAMES.len()) {
                let name = if depth == 0 {
                    ["a", "ab", "a b"][k].to_string()
                } else {
                    NAMES[(k + p) % NAMES.len()].to_string()
                };
                // Unique per parent: NAMES rotates from a per-parent offset.
                rows.push((next_id, parent, name, true, None, Some(1_000 + next_id as u64)));
                folders.push(next_id);
                next_level.push(next_id);
                next_id += 1;
            }
        }
        level = next_level;
    }
    for (n, &folder) in folders.iter().enumerate() {
        for f in 0..(1 + n % 3) {
            let id = next_id;
            next_id += 1;
            let size = (id as u64 * 7_919) % 100_000;
            rows.push((
                id,
                folder,
                format!("file-{f}.txt"),
                false,
                Some(size),
                Some(5_000 + (id as u64 * 31) % 997),
            ));
        }
    }
    // Moved folders: a low-id folder now lives under one created after it.
    for (moved, new_parent) in [
        (folders[5], folders[folders.len() - 1]),
        (folders[9], folders[folders.len() - 7]),
    ] {
        let row = rows.iter_mut().find(|row| row.0 == moved).expect("folder row");
        row.1 = new_parent;
        row.2 = "moved".to_string();
    }
    let fixture: Vec<FixtureRow<'_>> = rows
        .iter()
        .map(|(id, parent, name, dir, size, modified)| (*id, *parent, name.as_str(), *dir, *size, *modified))
        .collect();
    (arena_of(&fixture, 1), folders)
}

fn query(sort_by: Option<SearchSort>, exclude_system_dirs: bool, limit: u32) -> SearchQuery {
    SearchQuery {
        name_pattern: Some("*".to_string()),
        pattern_type: PatternType::Glob,
        min_size: None,
        max_size: None,
        modified_after: None,
        modified_before: None,
        is_directory: None,
        include_paths: None,
        exclude_dir_names: None,
        include_path_ids: None,
        count_only: false,
        limit,
        case_sensitive: Some(true),
        exclude_system_dirs: Some(exclude_system_dirs),
        sort_by,
    }
}

fn is_under(path: &str, roots: &[String]) -> bool {
    roots.iter().any(|root| {
        root == "/"
            || path == root
            || path
                .strip_prefix(root.as_str())
                .is_some_and(|rest| rest.starts_with('/'))
    })
}

/// Every row the whole-volume search returns for `q`, unlimited.
fn whole(index: &SearchIndex, q: &SearchQuery) -> Vec<SearchResultEntry> {
    search(
        index,
        &SearchQuery {
            limit: u32::MAX,
            ..q.clone()
        },
        &ImportanceWeights::empty(),
    )
    .expect("whole search")
    .entries
}

/// The whole-volume answer cut to `roots`: its rows under them, then the first `limit`.
fn filtered_full(all: &[SearchResultEntry], limit: u32, roots: &[String]) -> (Vec<SearchResultEntry>, u32) {
    let inside: Vec<SearchResultEntry> = all
        .iter()
        .filter(|&entry| is_under(&entry.path, roots))
        .cloned()
        .collect();
    let total = inside.len() as u32;
    (inside.into_iter().take(limit as usize).collect(), total)
}

#[test]
fn a_scoped_search_matches_the_filtered_whole_volume_search() {
    let (index, folders) = prefix_tree();
    // Every folder alone, plus pairs (nested: a folder and its child; siblings), a
    // spread of three, and the root sentinel.
    let mut scopes: Vec<Vec<i64>> = folders.iter().map(|&f| vec![f]).collect();
    for pair in folders.windows(2).step_by(3) {
        scopes.push(pair.to_vec());
    }
    scopes.push(vec![folders[0], folders[3], folders[40]]);
    scopes.push(vec![ARENA_ROOT_ID]);

    let mut checked = 0;
    for exclude_system_dirs in [false, true] {
        for sort_by in [None, Some(SearchSort::Size)] {
            for limit in [5, 10_000] {
                let q = query(sort_by, exclude_system_dirs, limit);
                let all = whole(&index, &q);
                let all_unexcluded = whole(&index, &query(sort_by, false, limit));
                for ids in &scopes {
                    let roots: Vec<String> = ids.iter().map(|&id| reconstruct_path_from_index(&index, id)).collect();
                    let scoped = search(
                        &index,
                        &SearchQuery {
                            include_path_ids: Some(ids.clone()),
                            ..q.clone()
                        },
                        &ImportanceWeights::empty(),
                    )
                    .expect("scoped search");
                    let (expected, total) = filtered_full(&all, limit, &roots);
                    assert_eq!(
                        format!("{:?}", scoped.entries),
                        format!("{expected:?}"),
                        "rows for scope {roots:?}, {sort_by:?}, excludes {exclude_system_dirs}"
                    );
                    assert_eq!(scoped.total_count, total, "total for scope {roots:?}");
                    // Hidden = what the excludes took out of this scope's matches.
                    let (_, unexcluded) = filtered_full(&all_unexcluded, limit, &roots);
                    assert_eq!(
                        scoped.hidden_by_excludes,
                        unexcluded - total,
                        "hidden for scope {roots:?}"
                    );
                    checked += 1;
                }
            }
        }
    }
    assert!(checked > 500, "the sweep ran short: {checked}");
}

/// The include check before its memo: walk up from the entry, one binary search per
/// ancestor. The reference the memoized walk must agree with on every row.
fn walked_inside(ids: &HashSet<i64>, index: &SearchIndex, entry_idx: usize) -> bool {
    let mut current_id = index.id(entry_idx);
    loop {
        if ids.contains(&current_id) {
            return true;
        }
        if current_id == ARENA_ROOT_ID || current_id == 0 {
            return false;
        }
        match index.index_of_id(current_id) {
            Some(idx) => current_id = index.parent_id(idx),
            None => return false,
        }
    }
}

/// The ground a path can't describe: orphans (a parent the arena doesn't hold), an
/// include root the arena doesn't hold, the root sentinel, and `0` above it. Every
/// row, judged in arena order with one memo per pass (the scan's per-chunk shape).
#[test]
fn the_memoized_include_check_agrees_with_the_ancestor_walk_on_every_row() {
    let (tree, folders) = prefix_tree();
    let mut rows: Vec<(i64, i64, String, bool)> = (0..tree.len())
        .map(|i| {
            (
                tree.id(i),
                tree.parent_id(i),
                tree.name(i).to_string(),
                tree.is_directory(i),
            )
        })
        .collect();
    let last = rows.last().expect("rows").0;
    // An orphaned folder (parent 900,000 isn't here) with a file, and a row under `0`.
    rows.push((last + 1, 900_000, "orphan".to_string(), true));
    rows.push((last + 2, last + 1, "lost.txt".to_string(), false));
    rows.push((last + 3, 0, "beside-root".to_string(), true));
    rows.push((last + 4, last + 3, "under-zero.txt".to_string(), false));
    let fixture: Vec<FixtureRow<'_>> = rows
        .iter()
        .map(|(id, parent, name, dir)| (*id, *parent, name.as_str(), *dir, Some(1), Some(1)))
        .collect();
    let index = arena_of(&fixture, 1);

    let q = query(None, false, 5);
    let weights = ImportanceWeights::empty();
    let ctx = SearchContext::for_test(&weights);
    for ids in [
        vec![folders[0]],
        vec![folders[2], folders[30]],
        vec![folders[1], folders[folders.len() - 1]],
        vec![900_000],
        vec![last + 1],
        vec![ARENA_ROOT_ID],
        vec![0],
        vec![0, folders[4]],
        vec![],
    ] {
        let filter = prepare_scope_filter(&q, &ResolvedScope::Ids(ids.clone()), true, &ctx, "").expect("filter");
        let set: HashSet<i64> = ids.iter().copied().collect();
        let mut memo = AncestorVerdicts::default();
        for i in 0..index.len() {
            let memoized = filter.verdict(&index, i, &mut memo) == ScopeVerdict::Inside;
            assert_eq!(
                memoized,
                walked_inside(&set, &index, i),
                "row id {} under {ids:?}",
                index.id(i)
            );
        }
    }
}
