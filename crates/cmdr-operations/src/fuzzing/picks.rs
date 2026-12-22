//! Which real paths a step's bits name, read off the side's tree as the step
//! finds it: the sources a mask picks, and the folders they can go to.

use cmdr_fs::app_path::{AppPathBuf, PathArithmetic};
use cmdr_fs::staging::is_cmdr_scratch_name;

use super::personality::SideStack;
use super::world::app;

/// The side's entries at depth one and two that a person would see (no
/// scratch names), sorted by path, each with whether it's a folder.
pub(super) fn user_entries(stack: &SideStack) -> Vec<(AppPathBuf, bool)> {
    let mut entries: Vec<(AppPathBuf, bool)> = stack
        .store
        .held_entries()
        .into_iter()
        .filter(|entry| {
            let path = entry.path.wire();
            let parts: Vec<&str> = path.trim_start_matches('/').split('/').collect();
            parts.len() <= 2 && !parts.iter().any(|part| is_cmdr_scratch_name(part))
        })
        .map(|entry| (app(&entry.path.wire()).to_owned(), entry.is_directory))
        .collect();
    entries.sort();
    entries
}

/// The sources a mask picks: up to three of the side's entries, all in the
/// first pick's folder, as one pane's selection always is. Bit `i` picks entry
/// `i` modulo the count; an empty mask picks the first entry.
pub(super) fn pick_sources(stack: &SideStack, mask: u8) -> Vec<AppPathBuf> {
    pick_from(&user_entries(stack), mask)
}

/// [`pick_sources`] over any sorted entry list.
pub(super) fn pick_from(entries: &[(AppPathBuf, bool)], mask: u8) -> Vec<AppPathBuf> {
    if entries.is_empty() {
        return Vec::new();
    }
    let mut picked: Vec<AppPathBuf> = Vec::new();
    for bit in 0..8 {
        if mask & (1 << bit) != 0 {
            let path = &entries[bit % entries.len()].0;
            if !picked.contains(path) {
                picked.push(path.clone());
            }
        }
    }
    if picked.is_empty() {
        picked.push(entries[0].0.clone());
    }
    let parent = picked[0].parent().map(ToOwned::to_owned);
    picked.retain(|path| path.parent().map(ToOwned::to_owned) == parent);
    picked.truncate(3);
    picked
}

/// The side's folders a person can pick as a destination: the root first,
/// then every folder (no scratch names), sorted.
pub(super) fn folders(stack: &SideStack) -> Vec<String> {
    let mut folders: Vec<String> = stack
        .store
        .held_entries()
        .into_iter()
        .filter(|entry| entry.is_directory && !entry.path.wire().split('/').any(is_cmdr_scratch_name))
        .map(|entry| entry.path.wire().into_owned())
        .collect();
    folders.sort();
    folders.insert(0, "/".to_owned());
    folders
}
