//! Watching a working copy's FOLDER. ❌ Never the file: many apps save by writing a new file and putting
//! it in the old one's place, and a watch on the old one hears nothing after that.

use std::path::Path;
use std::time::Duration;

use notify_debouncer_full::notify::{EventKind, RecommendedWatcher, RecursiveMode};
use notify_debouncer_full::{Config, DebounceEventResult, NoCache, new_debouncer_opt};

use super::LOG_TARGET;
use super::outside::Held;

/// One save is a handful of events. The session has a quiet period of its own on top.
const DEBOUNCE: Duration = Duration::from_millis(100);

/// Tells `on_touch` of everything that happens right inside `folder` but reads, until dropped.
pub(super) fn folder(folder: &Path, on_touch: Box<dyn Fn() + Send + Sync>) -> Option<Held> {
    let mut debouncer = new_debouncer_opt::<_, RecommendedWatcher, NoCache>(
        Config::default().with_timeout(DEBOUNCE),
        move |batch: DebounceEventResult| {
            // A watch that broke is worth a look too. Our own reads aren't, or every look asks for another.
            let is_news = batch.is_err()
                || batch.is_ok_and(|events| events.iter().any(|event| !matches!(event.kind, EventKind::Access(_))));
            if is_news {
                on_touch();
            }
        },
        NoCache,
    )
    .map_err(|e| log::warn!(target: LOG_TARGET, "no watcher for a working copy: {:?}", e.kind))
    .ok()?;
    debouncer
        .watch(folder, RecursiveMode::NonRecursive)
        .map_err(|e| log::warn!(target: LOG_TARGET, "couldn't watch a working copy: {:?}", e.kind))
        .ok()?;
    Some(Box::new(debouncer))
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;
    use std::sync::atomic::{AtomicUsize, Ordering};

    use super::*;
    use crate::test_support::{TestDir, wait_until};

    /// The three ways apps save, each heard by the real watcher.
    #[test]
    fn every_way_of_saving_is_heard() {
        let dir = TestDir::new("remote-edit-watch");
        let copy = dir.join("site.conf");
        std::fs::write(&copy, "one").expect("written");
        let heard = Arc::new(AtomicUsize::new(0));
        let count = Arc::clone(&heard);
        let on_touch = Box::new(move || {
            count.fetch_add(1, Ordering::SeqCst);
        });
        let _watch = folder(&dir, on_touch).expect("watches");
        let saves: [&dyn Fn(); 3] = [
            &|| std::fs::write(&copy, "in place").expect("written"),
            &|| {
                let temp = dir.join("site.conf.tmp");
                std::fs::write(&temp, "by rename").expect("written");
                std::fs::rename(&temp, &copy).expect("renamed");
            },
            &|| {
                std::fs::remove_file(&copy).expect("removed");
                std::fs::write(&copy, "anew").expect("written");
            },
        ];
        for save in saves {
            let before = heard.load(Ordering::SeqCst);
            save();
            wait_until(Duration::from_secs(20), "the save is heard", || {
                heard.load(Ordering::SeqCst) > before
            });
        }
    }
}
