//! The full re-reads a watch asks for, one at a time per folder: what asks while one runs waits for its end,
//! and however many ask, one more read follows. Without it, a move of many files filled the runtime with reads
//! of one huge folder, and nothing else got a turn, the Cancel included. `DETAILS.md` § "One re-read at a time".

use std::collections::HashMap;
use std::sync::Mutex;

use cmdr_fs::app_path::AppPathBuf;
use cmdr_fs::ignore_poison::IgnorePoison;
use cmdr_listing::ListingId;

use super::ListingWatches;

/// The folders being re-read for a watch now.
// DEFAULT-OK: none is.
#[derive(Default)]
pub(super) struct Rereads(Mutex<Folders>);

// DEFAULT-OK: nothing is being read.
#[derive(Default)]
struct Folders {
    /// The last [`Reread::turn`] handed out.
    turns: u64,
    reading: HashMap<AppPathBuf, Reread>,
}

/// One folder's re-read.
struct Reread {
    /// Which run it is, so one that was given up on doesn't end the one after it.
    turn: u64,
    /// The listing being read now.
    now: ListingId,
    /// Those to read once it's through.
    next: Vec<ListingId>,
}

impl ListingWatches {
    /// Re-reads `listing_id`'s folder soon: now, or once the read of that folder that's running is through.
    /// Callable from any thread.
    pub(super) fn reread_soon(&self, listing_id: &ListingId) {
        let listings = self.0.side.listings();
        let Some((_, folder)) = listings.location(listing_id) else {
            return;
        };
        let turn = {
            let mut folders = self.0.rereads.0.lock_ignore_poison();
            // ❗ Once its listing is closed, a read counts as given up on: one on a mount that died may never
            // return, and the folder's next pane must not wait for it.
            let mut next = Vec::new();
            if let Some(running) = folders.reading.get_mut(&folder) {
                if listings.contains(&running.now) {
                    if !running.next.contains(listing_id) {
                        running.next.push(listing_id.clone());
                    }
                    return;
                }
                next = std::mem::take(&mut running.next);
                next.retain(|waiting| waiting != listing_id);
            }
            folders.turns += 1;
            let turn = folders.turns;
            let reread = Reread {
                turn,
                now: listing_id.clone(),
                next,
            };
            folders.reading.insert(folder.clone(), reread);
            turn
        };
        let run = Run {
            watches: self.clone(),
            folder,
            turn,
        };
        // The host's runtime, not `tokio::spawn`: this runs on a debouncer thread or the blocking pool, and
        // neither is in a Tokio context.
        let runtime = self.0.side.host().runtime();
        let mut reading = Some(listing_id.clone());
        runtime.spawn(async move {
            while let Some(listing_id) = reading {
                run.watches.handle_directory_change(&listing_id).await;
                reading = run.next();
            }
        });
    }
}

#[cfg(test)]
impl ListingWatches {
    /// Whether `folder` is being re-read for a watch.
    pub(crate) fn is_rereading(&self, folder: &cmdr_fs::app_path::AppPath) -> bool {
        self.0.rereads.0.lock_ignore_poison().reading.contains_key(folder)
    }
}

/// A folder's re-reads under way. Dropped however they end, a panic included, so none waits for them for good.
struct Run {
    watches: ListingWatches,
    folder: AppPathBuf,
    turn: u64,
}

impl Run {
    /// The listing to read next, or `None` when nothing asked meanwhile, which ends this run.
    fn next(&self) -> Option<ListingId> {
        let mut folders = self.watches.0.rereads.0.lock_ignore_poison();
        let running = folders
            .reading
            .get_mut(&self.folder)
            .filter(|it| it.turn == self.turn)?;
        if running.next.is_empty() {
            folders.reading.remove(&self.folder);
            return None;
        }
        running.now = running.next.remove(0);
        Some(running.now.clone())
    }
}

impl Drop for Run {
    fn drop(&mut self) {
        let mut folders = self.watches.0.rereads.0.lock_ignore_poison();
        if folders.reading.get(&self.folder).is_some_and(|it| it.turn == self.turn) {
            folders.reading.remove(&self.folder);
        }
    }
}
