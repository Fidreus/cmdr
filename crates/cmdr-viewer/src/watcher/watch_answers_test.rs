//! What a LIVE watch on a viewed file's folder answers to each kind of change, and which of
//! those reach the viewer. Hand-run on macOS (`cmdr_fs::testing::watch_answers`).

use cmdr_fs::testing::watch_answers::{Folders, Heard};
use notify_debouncer_full::notify::EventKind;
use notify_debouncer_full::notify::event::Flag;

use super::*;

/// What the watch makes of the file as it is now, after a batch of events about it.
fn answer_for(sub: &ViewerSubscription) -> WatcherEvent {
    let state = Arc::clone(&VIEWER_WATCHER_MANAGER.inner.lock_ignore_poison().states[sub.path()]);
    classify_and_emit(&state);
    sub.try_recv().expect("every look is answered")
}

/// The four answers, each against what the last look saw.
#[test]
fn a_look_at_the_file_answers_what_became_of_it() {
    let dir = tempfile::tempdir().expect("tempdir");
    let log = dir.path().join("app.log");
    fs::write(&log, b"one\n").unwrap();
    let sub = VIEWER_WATCHER_MANAGER.subscribe(&log).expect("subscribe");

    assert_eq!(answer_for(&sub), WatcherEvent::MetadataOnly);
    fs::write(&log, b"one\ntwo\n").unwrap();
    assert_eq!(answer_for(&sub), WatcherEvent::Grew(8));
    assert_eq!(answer_for(&sub), WatcherEvent::MetadataOnly);
    fs::write(&log, b"new\n").unwrap();
    assert_eq!(answer_for(&sub), WatcherEvent::Shrunk);
    let staged = dir.path().join("staged");
    fs::write(&staged, b"swapped in, and longer\n").unwrap();
    fs::rename(&staged, &log).unwrap();
    // Without a file id to go by, the size decides.
    let swapped = answer_for(&sub);
    assert!(
        swapped == WatcherEvent::Replaced || (!cfg!(unix) && swapped == WatcherEvent::Grew(23)),
        "got {swapped:?}"
    );
    fs::remove_file(&log).unwrap();
    assert_eq!(answer_for(&sub), WatcherEvent::Replaced);
}

/// The watch sits on the folder, so it hears about every neighbor too.
#[test]
fn a_neighbors_change_is_none_of_the_viewers() {
    use notify_debouncer_full::notify::event::{CreateKind, RemoveKind};

    let folder = Path::new("logs");
    let log = folder.join("app.log");
    let event = |kind: EventKind, path: &Path| Event::new(kind).add_path(path.to_path_buf());
    let (removed, created) = (EventKind::Remove(RemoveKind::Any), EventKind::Create(CreateKind::Any));

    assert!(concerns(&event(created, &log), &log));
    assert!(concerns(&event(removed, folder), &log));
    assert!(!concerns(&event(removed, &folder.join("other.log")), &log));
    assert!(!concerns(&event(created, folder), &log));
}

/// Two windows on one file: closing one leaves the other listening.
#[test]
fn one_window_letting_go_keeps_the_others_watch() {
    let dir = tempfile::tempdir().expect("tempdir");
    let log = dir.path().join("app.log");
    fs::write(&log, b"one\n").unwrap();
    let closed = VIEWER_WATCHER_MANAGER.subscribe(&log).expect("subscribe");
    let open = VIEWER_WATCHER_MANAGER.subscribe(&log).expect("subscribe");
    drop(closed);
    assert_eq!(test_only_emit(open.path(), WatcherEvent::Shrunk), 1);
    assert_eq!(open.try_recv(), Some(WatcherEvent::Shrunk));
}

/// A folder holding `app.log` and what the watch says about it.
struct Tailed {
    folders: Folders,
    log: PathBuf,
    heard: Heard<Event>,
    _debouncer: Debouncer<RecommendedWatcher, NoCache>,
}

fn lost_events() -> Event {
    Event::new(EventKind::Other).set_flag(Flag::Rescan)
}

impl Tailed {
    fn new(label: &str) -> Self {
        let folders = Folders::new(label);
        let log = folders.watched.join("app.log");
        fs::write(&log, b"one\n").expect("write the log");
        let (tx, reports) = std::sync::mpsc::channel();
        let debouncer = debouncer_on(&folders.watched, move |result| {
            match result {
                Ok(events) => events.into_iter().for_each(|event| drop(tx.send(event.event))),
                // The watch takes an error as events lost.
                Err(_) => drop(tx.send(lost_events())),
            }
        })
        .expect("the watch arms");
        Self {
            heard: Heard::on(&folders.watched, reports, |event: &Event| event.paths.clone()),
            folders,
            log,
            _debouncer: debouncer,
        }
    }

    /// The kinds of the events since the last look that name the log, in order.
    fn said(&mut self) -> Vec<EventKind> {
        let heard = self.heard.up_to_now();
        heard
            .iter()
            .filter(|event| concerns(event, &self.log))
            .map(|event| event.kind)
            .collect()
    }
}

/// A log's whole life: appended to, rotated away, made anew, deleted.
#[cfg_attr(target_os = "macos", ignore = "arms a real FSEvents stream: run by hand")]
#[test]
fn every_change_to_the_file_reaches_the_viewer() {
    use std::io::Write as _;

    let mut tailed = Tailed::new("viewer-answers");
    let (log, rotated) = (tailed.log.clone(), tailed.folders.watched.join("app.log.1"));

    let mut file = fs::OpenOptions::new().append(true).open(&log).expect("open");
    file.write_all(b"two\n").expect("append");
    if cfg!(any(windows, target_os = "macos")) {
        // NTFS and macOS report an append once the writer closes the file.
        drop(file);
        assert!(!tailed.said().is_empty(), "an append");
    } else {
        assert!(!tailed.said().is_empty(), "an append, the writer still holding it open");
    }

    fs::rename(&log, &rotated).expect("rotate");
    assert!(!tailed.said().is_empty(), "a rename away");
    fs::write(&log, b"new\n").expect("create");
    assert!(!tailed.said().is_empty(), "a create");
    fs::rename(&rotated, &log).expect("rename back");
    assert!(!tailed.said().is_empty(), "a rename over it");
    fs::remove_file(&log).expect("delete");
    let said = tailed.said();
    assert!(matches!(said.last(), Some(EventKind::Remove(_))), "a delete: {said:?}");

    fs::write(&log, b"blink\n").expect("create");
    fs::remove_file(&log).expect("delete at once");
    let said = tailed.said();
    assert!(matches!(said.last(), Some(EventKind::Remove(_))), "a blink: {said:?}");
}

/// The folder around the file going takes the file with it, and that's heard, as are events
/// the OS lost, which name no file at all.
#[cfg_attr(target_os = "macos", ignore = "arms a real FSEvents stream: run by hand")]
#[test]
fn the_folder_going_and_lost_events_reach_the_viewer() {
    let mut tailed = Tailed::new("viewer-answers-root");
    let log = tailed.log.clone();
    assert!(concerns(&lost_events(), &log));

    cmdr_fs::dir_read::remove_dir_all(&tailed.folders.watched).expect("delete the folder");

    tailed.heard.next_where(|event| concerns(event, &log));
}

/// The viewer reads what it tails, so a read that came back as news would wake it for every
/// line it takes in. inotify reports opens.
#[cfg_attr(target_os = "macos", ignore = "arms a real FSEvents stream: run by hand")]
#[test]
fn reading_the_file_never_reaches_the_viewer() {
    let mut tailed = Tailed::new("viewer-answers-read");

    fs::read(&tailed.log).expect("read");

    assert_eq!(tailed.said(), []);
}
