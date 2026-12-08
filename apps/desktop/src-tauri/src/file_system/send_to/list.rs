//! The list rules: most recently used first, one entry per app, at most [`MAX_APPS`]. Pure, so
//! every OS tests them.

use super::super::open_rules::RuleApp;
use super::super::open_rules::rules::same_app;
use super::{SendToEntry, SendToRefusal};

/// How many apps the list keeps. A short list reads at a glance at the top of a submenu; past it,
/// the least recently used goes.
pub const MAX_APPS: usize = 5;

/// Puts `app` first, used at `now` (Unix seconds): an app already listed moves up, with the
/// fresher path and name, and the least recently used falls off past [`MAX_APPS`].
pub fn note_used(list: &mut Vec<SendToEntry>, app: RuleApp, now: u64) {
    list.retain(|entry| !same_app(&entry.app, &app));
    list.insert(0, SendToEntry { app, last_used: now });
    list.truncate(MAX_APPS);
}

/// Removes the entry at `index`.
pub fn remove(list: &mut Vec<SendToEntry>, index: u32) -> Result<(), SendToRefusal> {
    let index = usize::try_from(index).map_err(|_| SendToRefusal::IndexOutOfRange)?;
    if index >= list.len() {
        return Err(SendToRefusal::IndexOutOfRange);
    }
    list.remove(index);
    Ok(())
}

/// A list as read from its file, put back in shape: most recently used first, an app listed
/// twice kept once (its most recent use), and no more than [`MAX_APPS`]. Answers how many
/// entries it dropped, for a log line: a hand-edited file isn't a recovery.
pub fn tidy_loaded(loaded: Vec<SendToEntry>) -> (Vec<SendToEntry>, usize) {
    let before = loaded.len();
    let mut sorted = loaded;
    // Stable: entries used in the same second keep the file's order.
    sorted.sort_by_key(|entry| std::cmp::Reverse(entry.last_used));
    let mut tidy: Vec<SendToEntry> = Vec::with_capacity(sorted.len().min(MAX_APPS));
    for entry in sorted {
        if !tidy.iter().any(|kept| same_app(&kept.app, &entry.app)) {
            tidy.push(entry);
        }
    }
    tidy.truncate(MAX_APPS);
    let dropped = before - tidy.len();
    (tidy, dropped)
}
