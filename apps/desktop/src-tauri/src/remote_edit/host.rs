//! Every editing session of this run: who they are, how to reach one, and what they share (the stores,
//! the settings, the promise not to nap, the originals' last hours). What one session does is its
//! actor's (`actor.rs`).

use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, Weak, mpsc as std_mpsc};
use std::time::{Duration, Instant};

use cmdr_fs::app_path::AppPath;
use cmdr_fs::ignore_poison::IgnorePoison;
use cmdr_fs::volume::VolumeId;
use cmdr_fs::volume::host::same_place::PlaceLook;
use cmdr_operation_log::types::OperationId;
use cmdr_operations::{OriginalLook, SaveLanded};
use cmdr_remote_edit::{
    Action, Event, LogEntryId, Originals, QuitAnswer, RemoteFile, Session, SessionId, SessionStore, Settings, Ticket,
};
use tokio::sync::{Notify, Semaphore, mpsc, watch};

use super::LOG_TARGET;
use super::outside::{Held, News, Outside};
use super::server::is_one_place;
use super::sessions::{Finished, Live, Msg, OpenRequest, Orphan, PlaceMoved, Sessions};
use super::snapshot;
use super::wire::{RemoteEditActionError, RemoteEdits, UnsentEdit};
use crate::settings::RemoteEditSettings;

/// How long the working copy lies still before a save is read.
const QUIET_PERIOD: Duration = Duration::from_secs(1);

/// How many files one server sends at once, for Enter on many files. The rest wait their turn.
const DOWNLOADS_AT_ONCE: usize = 4;

/// How long changes gather before the frontend hears of them.
const PUBLISH_AFTER: Duration = Duration::from_millis(80);

/// How long the housekeeping sleeps at most: a computer that slept through a due time notices then.
const LONGEST_NAP: Duration = Duration::from_secs(3_600);

/// How long a quit waits for each session to take in the answer.
const ANSWER_TIMEOUT: Duration = Duration::from_millis(500);

/// Why the folder of working copies has to stay.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum WipeHeld {
    /// This many files have saves their server may lack, or are busy, or wouldn't go to the Trash.
    Unsent(usize),
    /// Something is in this folder that no list shows, or nobody can read what is.
    Left(PathBuf),
}

pub(crate) struct Host {
    me: Weak<Self>,
    pub(crate) outside: Arc<dyn Outside>,
    pub(crate) store: SessionStore,
    pub(crate) originals: Originals,
    pub(crate) sessions: Mutex<Sessions>,
    settings: Mutex<RemoteEditSettings>,
    /// Files open: once the leftovers of the last run are in the books, and not while a wipe asks everyone.
    pub(super) opens: watch::Sender<bool>,
    /// Takes files to open, and requests whose session ended under them (`starting.rs`).
    pub(super) again: mpsc::UnboundedSender<OpenRequest>,
    pub(super) next: AtomicU64,
    is_publishing: AtomicBool,
    pub(super) is_closed: AtomicBool,
    awake: Mutex<Option<Held>>,
    downloads: Mutex<HashMap<VolumeId, Arc<Semaphore>>>,
    chores: Notify,
}

impl Host {
    pub(crate) fn new(
        outside: Arc<dyn Outside>,
        store: SessionStore,
        originals: Originals,
        again: mpsc::UnboundedSender<OpenRequest>,
    ) -> Arc<Self> {
        let settings = outside.settings();
        let host = Arc::new_cyclic(|me| Self {
            me: Weak::clone(me),
            outside,
            store,
            originals,
            sessions: Mutex::default(),
            settings: Mutex::new(settings),
            opens: watch::channel(false).0,
            again,
            next: AtomicU64::new(0),
            is_publishing: AtomicBool::new(false),
            is_closed: AtomicBool::new(false),
            awake: Mutex::default(),
            downloads: Mutex::default(),
            chores: Notify::new(),
        });
        tauri::async_runtime::spawn(Arc::clone(&host).keep_house());
        host
    }

    /// The turns to download from `volume`. One server that stalls doesn't hold up another's files.
    pub(crate) fn download_turns(&self, volume: &VolumeId) -> Arc<Semaphore> {
        let mut downloads = self.downloads.lock_ignore_poison();
        let turns = downloads
            .entry(volume.clone())
            .or_insert_with(|| Arc::new(Semaphore::new(DOWNLOADS_AT_ONCE)));
        Arc::clone(turns)
    }

    pub(crate) fn settings(&self) -> Settings {
        let settings = *self.settings.lock_ignore_poison();
        Settings {
            auto_upload: settings.upload_on_save,
            quiet_period: QUIET_PERIOD,
            keep_originals_up_to: settings.keep_originals_up_to,
        }
    }

    pub(crate) fn settings_changed(&self) {
        *self.settings.lock_ignore_poison() = self.outside.settings();
        self.tell_all(|_| Some(Event::SettingsChanged));
        self.chores.notify_one();
    }

    pub(crate) fn is_editing(&self, volume: &VolumeId, path: &AppPath) -> bool {
        let file = RemoteFile {
            volume: volume.clone(),
            path: path.wire().into_owned(),
        };
        self.sessions.lock_ignore_poison().editing(&file).is_some()
    }

    /// Moves a leftover's files to the Trash, and its folder away. Blocks.
    pub(crate) fn trash_orphan(&self, id: &SessionId) -> Result<(), RemoteEditActionError> {
        let is_there = |orphans: &[Orphan]| orphans.iter().any(|orphan| orphan.id == *id);
        if !is_there(&self.sessions.lock_ignore_poison().orphans) {
            return Err(RemoteEditActionError::SessionOver);
        }
        self.store
            .trash_orphan(id, &|path| self.outside.trash(path))
            .map_err(|e| {
                log::warn!(target: LOG_TARGET, "a leftover edit stays where it is: {:?}", e.kind());
                RemoteEditActionError::FilesStayed
            })?;
        self.sessions
            .lock_ignore_poison()
            .orphans
            .retain(|orphan| orphan.id != *id);
        self.changed();
        Ok(())
    }

    /// An actor's session is over: nobody can reach it from here on.
    pub(crate) fn retire(&self, key: u64, finished: Option<Finished>) {
        let mut sessions = self.sessions.lock_ignore_poison();
        let Some(live) = sessions.live.remove(&key) else {
            return;
        };
        if let Some(finished) = finished {
            sessions.finished.insert(live.id, finished);
        }
        drop(sessions);
        self.chores.notify_one();
        self.changed();
    }

    // ── Reaching sessions ───────────────────────────────────────────────────────────────────────

    /// Sends one session `event`. `false` when there's no such session.
    pub(crate) fn tell(&self, id: &str, event: Event<OriginalLook>) -> bool {
        let sessions = self.sessions.lock_ignore_poison();
        sessions
            .find(id)
            .is_some_and(|live| live.tx.send(Msg::Event(event)).is_ok())
    }

    /// The person says that what `id`'s row showed them as `shown` is their server. ❗ They say it of the
    /// server, so every other save hears it that waits on the volume, knew the same place, and was shown
    /// this same one. One that waits and wasn't shown anything yet looks for this one from now on.
    pub(crate) fn accept_place(&self, id: &str, shown: Ticket) -> bool {
        let accept = |place| Msg::Event(Event::Acted(Action::AcceptPlace { place }));
        let sessions = self.sessions.lock_ignore_poison();
        let Some(asked) = sessions.find(id) else {
            return false;
        };
        let its = asked.session.unrecognized().filter(|(seen, _)| *seen == shown);
        if let (Some((_, now)), Some(was), Some(file)) = (its, asked.session.place(), asked.session.file()) {
            let others = sessions.live.values().filter(|live| {
                let session = &live.session;
                live.id != asked.id
                    && session.awaits_server()
                    && session.file().is_some_and(|other| other.volume == file.volume)
                    && session.place().is_some_and(|known| is_one_place(known, was))
            });
            for other in others {
                // One that just ended needs no news.
                match other.session.unrecognized() {
                    Some((seen, look)) if is_one_place(look, now) => {
                        let _ = other.tx.send(accept(seen));
                    }
                    Some(_) => {}
                    None => {
                        let (was, now, seen_at) = (Some(was.clone()), now.clone(), Instant::now());
                        let _ = other.tx.send(Msg::PlaceMoved(PlaceMoved { was, now, seen_at }));
                        let _ = other.tx.send(Msg::Event(Event::ServerBack));
                    }
                }
            }
        }
        asked.tx.send(accept(shown)).is_ok()
    }

    fn tell_all(&self, event: impl Fn(&Live) -> Option<Event<OriginalLook>>) {
        for live in self.sessions.lock_ignore_poison().live.values() {
            if let Some(event) = event(live) {
                let _ = live.tx.send(Msg::Event(event)); // one that just ended needs no news
            }
        }
    }

    /// The server behind `volume` can be reached (again).
    pub(crate) fn server_arrived(&self, volume: &VolumeId) {
        self.tell_all(|live| {
            let is_its = live.session.file().is_some_and(|file| file.volume == *volume);
            is_its.then_some(Event::ServerBack)
        });
        // The list names the server again.
        self.changed();
    }

    /// Something landed on `volume`, so everybody else who knows its place learns what it's known by now.
    /// `from`: the session that did it, which knows already.
    pub(crate) fn place_moved(&self, volume: &VolumeId, moved: &PlaceMoved, from: Option<u64>) {
        let mut sessions = self.sessions.lock_ignore_poison();
        for (key, live) in &sessions.live {
            if Some(*key) != from && live.session.file().is_some_and(|file| file.volume == *volume) {
                let _ = live.tx.send(Msg::PlaceMoved(moved.clone())); // one that just ended needs no news
            }
        }
        for over in sessions.finished.values_mut().filter(|over| over.volume == *volume) {
            if over.place.as_ref().is_some_and(|known| moved.is_of(known)) {
                over.place = Some(moved.now.clone());
            }
        }
    }

    /// [`Sessions::place_of_entry`].
    pub(crate) fn place_of_edit(&self, op_id: &OperationId) -> Option<PlaceLook> {
        self.sessions.lock_ignore_poison().place_of_entry(op_id.as_str())
    }

    /// The write engine put `op_id`'s original back, whoever asked for it.
    pub(crate) fn original_went_back(&self, op_id: &OperationId, volume: &VolumeId, landed: &SaveLanded) {
        if let Some(now) = landed.place.clone() {
            let (was, seen_at) = (self.place_of_edit(op_id), landed.place_seen_at);
            self.place_moved(volume, &PlaceMoved { was, now, seen_at }, None);
        }
        let sessions = self.sessions.lock_ignore_poison();
        let is_its = |live: &&Live| {
            live.session
                .log_entry()
                .is_some_and(|entry| entry.as_str() == op_id.as_str())
        };
        if let Some(live) = sessions.live.values().find(is_its) {
            let _ = live.tx.send(Msg::WentBack(landed.look)); // one that just ended needs no news
        }
    }

    // ── What everyone sees ──────────────────────────────────────────────────────────────────────

    pub(crate) fn update(&self, key: u64, session: &Session<OriginalLook>) {
        let mut sessions = self.sessions.lock_ignore_poison();
        if let Some(live) = sessions.live.get_mut(&key) {
            live.session = session.clone();
            live.is_server_away &= session.is_busy();
        }
        drop(sessions);
        self.changed();
    }

    /// An upload waits for its server, or goes on.
    pub(crate) fn server_away(&self, key: u64, is_away: bool) {
        let mut sessions = self.sessions.lock_ignore_poison();
        let Some(live) = sessions.live.get_mut(&key) else {
            return;
        };
        let was_away = std::mem::replace(&mut live.is_server_away, is_away);
        drop(sessions);
        if was_away != is_away {
            self.changed();
        }
    }

    pub(crate) fn download_moved(&self, key: u64, done: u64, total: Option<u64>) {
        let mut sessions = self.sessions.lock_ignore_poison();
        if let Some(live) = sessions.live.get_mut(&key) {
            live.opened = (done, total);
        }
        drop(sessions);
        self.changed_in(PUBLISH_AFTER * 3);
    }

    pub(crate) fn list(&self) -> RemoteEdits {
        snapshot::of(&self.sessions.lock_ignore_poison(), &self.settings(), &*self.outside)
    }

    /// Something the frontend shows moved. Gathers what moves with it.
    pub(crate) fn changed(&self) {
        self.stay_awake_if_listed();
        self.changed_in(PUBLISH_AFTER);
    }

    fn changed_in(&self, wait: Duration) {
        if self.is_publishing.swap(true, Ordering::SeqCst) {
            return;
        }
        let Some(host) = self.me.upgrade() else {
            self.is_publishing.store(false, Ordering::SeqCst);
            return;
        };
        tauri::async_runtime::spawn(async move {
            tokio::time::sleep(wait).await;
            host.is_publishing.store(false, Ordering::SeqCst);
            host.outside.tell(News::Changed(host.list()));
        });
    }

    fn stay_awake_if_listed(&self) {
        let is_listed = self
            .sessions
            .lock_ignore_poison()
            .live
            .values()
            .any(|live| live.session.is_listed());
        let mut awake = self.awake.lock_ignore_poison();
        if !is_listed {
            *awake = None;
        } else if awake.is_none() {
            *awake = self.outside.stay_awake();
        }
    }

    // ── The originals' last hours, and sessions nobody saved in ─────────────────────────────────

    pub(crate) fn chores_moved(&self) {
        self.chores.notify_one();
    }

    async fn keep_house(self: Arc<Self>) {
        let mut opens = self.opens.subscribe();
        if opens.wait_for(|opens| *opens).await.is_err() {
            return;
        }
        while !self.is_closed.load(Ordering::SeqCst) {
            let host = Arc::clone(&self);
            let due = tauri::async_runtime::spawn_blocking(move || host.do_chores()).await;
            let Ok(Some(due)) = due else {
                // Nothing has a date: the next session that ends or goes dormant says so.
                self.chores.notified().await;
                continue;
            };
            let wait = Duration::from_millis(due.saturating_sub(self.outside.now().0)).min(LONGEST_NAP);
            tokio::select! {
                () = self.outside.after(wait) => {}
                () = self.chores.notified() => {}
            }
        }
    }

    /// Lets go of what's due, and answers when the next thing is. Blocks.
    fn do_chores(&self) -> Option<u64> {
        let now = self.outside.now();
        let in_use: HashSet<LogEntryId> = {
            let sessions = self.sessions.lock_ignore_poison();
            let awake = sessions.live.values().filter(|live| !live.session.is_dormant());
            awake.filter_map(|live| live.session.log_entry().cloned()).collect()
        };
        let keep_for = self.settings.lock_ignore_poison().keep_originals_for;
        let expired = self.originals.expire(&in_use, keep_for, now);
        for entry in &expired.removed {
            if let Some(engine) = self.outside.operations() {
                let _ = engine
                    .operation_log()
                    .note_edit_original_gone(&OperationId::from_wire(entry.as_str())); // an entry that says so already
            }
            self.tell_all(|live| (live.session.log_entry() == Some(entry)).then_some(Event::OriginalGone));
        }
        let mut stale = None;
        for live in self.sessions.lock_ignore_poison().live.values() {
            let Some(at) = live.session.goes_stale_at() else {
                continue;
            };
            if at <= now {
                let _ = live.tx.send(Msg::Event(Event::TimeWentBy)); // one that just ended needs no news
            } else {
                stale = Some(stale.map_or(at.0, |next: u64| next.min(at.0)));
            }
        }
        [expired.next_due.map(|due| due.0), stale].into_iter().flatten().min()
    }

    // ── Quitting, and the end of all of it ──────────────────────────────────────────────────────

    /// Gives every session the person's answer. From then on [`Self::is_busy`] tells whether uploads are
    /// running. Blocks for half a second at most: one that's in the middle of something hears of it later.
    pub(crate) fn quitting(&self, answer: QuitAnswer) {
        self.ask_all(&Event::Quitting(answer), ANSWER_TIMEOUT);
    }

    /// The files whose newest saves their server may lack. A copy that was touched a moment ago is read first,
    /// and counts if that takes too long. Blocks for half a second at most.
    pub(crate) fn unsent(&self) -> Vec<UnsentEdit> {
        self.read_what_was_touched();
        snapshot::unsent(&self.sessions.lock_ignore_poison(), &*self.outside)
    }

    /// Has every session whose copy was touched read it now, so the books say whether that was a save. Blocks,
    /// as [`Self::quitting`] does.
    fn read_what_was_touched(&self) {
        self.ask(&Event::LookNow, ANSWER_TIMEOUT, Live::is_unsure);
    }

    /// [`Self::read_what_was_touched`], off the async threads: before a question that speaks of an edit.
    pub(super) async fn touched_copies_read(&self) {
        if let Some(host) = self.me.upgrade() {
            let reading = tauri::async_runtime::spawn_blocking(move || host.read_what_was_touched());
            let _ = reading.await; // then the books say what they said
        }
    }

    /// Waits until every session has taken in what it was told so far.
    #[cfg(test)]
    pub(super) fn settings_heard(&self) {
        self.ask_all(&Event::SettingsChanged, Duration::from_secs(5));
    }

    fn ask_all(&self, event: &Event<OriginalLook>, limit: Duration) -> usize {
        self.ask(event, limit, |_| true)
    }

    /// Tells `whom` `event`, and waits until each has taken it in, its own files' work included. For
    /// `limit` at most: answers how many haven't by then. Blocks.
    fn ask(&self, event: &Event<OriginalLook>, limit: Duration, whom: impl Fn(&Live) -> bool) -> usize {
        let (heard, all_heard) = std_mpsc::channel();
        let mut sessions = self.sessions.lock_ignore_poison();
        for live in sessions.live.values_mut().filter(|live| whom(live)) {
            // One that just ended has nothing to say.
            if live.tx.send(Msg::Asked(event.clone(), heard.clone())).is_ok() {
                live.unheard += 1;
            }
        }
        drop(sessions);
        drop(heard);
        let deadline = Instant::now() + limit;
        // Until everyone has answered or ended, or the time is up.
        while let Ok(()) = all_heard.recv_timeout(deadline.saturating_duration_since(Instant::now())) {}
        let sessions = self.sessions.lock_ignore_poison();
        sessions.live.values().filter(|live| live.unheard > 0).count()
    }

    /// A session took in what [`Self::ask_all`] told it.
    pub(crate) fn heard(&self, key: u64) {
        if let Some(live) = self.sessions.lock_ignore_poison().live.get_mut(&key) {
            live.unheard = live.unheard.saturating_sub(1);
        }
    }

    /// Whether an unsent edit is moving, or may be about to: ❗ a session that hasn't heard of the quit yet
    /// counts, or the quit would leave without its edit. One that waits for its server doesn't: it may never
    /// come. One that never answers does, so whoever waits for this needs a deadline.
    pub(crate) fn is_busy(&self) -> bool {
        let sessions = self.sessions.lock_ignore_poison();
        let is_moving = |live: &Live| live.session.is_busy() && live.session.may_have_unsent() && !live.is_server_away;
        sessions.live.values().any(|live| live.unheard > 0 || is_moving(live))
    }

    /// "Delete all Cmdr data" is about to remove the folder of working copies. ❗ Asks the disk, ❌ never the
    /// books alone: a watcher may not have reported a save yet, and the launch may still be looking. On `Err`
    /// nothing may be deleted, and editing goes on. On `Ok` it's over for this run. Waits up to `patience` for
    /// each answer. Blocks.
    pub(crate) fn let_go_for_wipe(&self, patience: Duration) -> Result<(), WipeHeld> {
        let left = || WipeHeld::Left(self.store.root().to_path_buf());
        let mut opens = self.opens.subscribe();
        let has_launched = tauri::async_runtime::block_on(async {
            let has_launched = opens.wait_for(|opens| *opens);
            tokio::time::timeout(patience, has_launched)
                .await
                .is_ok_and(|launched| launched.is_ok())
        });
        if !has_launched {
            return Err(left());
        }
        {
            // Under the lock every open takes, so none is halfway in. They wait for the answer.
            let _sessions = self.sessions.lock_ignore_poison();
            self.opens.send_replace(false);
        }
        let ended = self.end_all_saved(patience).and_then(|()| {
            // The disk has the last word: a folder no launch could read is on no list.
            match SessionStore::folders_left(self.store.root()) {
                Ok(0) => Ok(()),
                Ok(_) | Err(_) => Err(left()),
            }
        });
        if ended.is_ok() {
            self.close();
            self.originals.clear_all();
        }
        self.opens.send_replace(true);
        ended
    }

    /// Ends every session once all of them are certainly saved, and moves the leftovers nobody could place to
    /// the Trash, since they may hold an edit.
    fn end_all_saved(&self, patience: Duration) -> Result<(), WipeHeld> {
        let held = |count: usize| {
            if count > 0 {
                Err(WipeHeld::Unsent(count))
            } else {
                Ok(())
            }
        };
        held(self.ask_all(&Event::LookNow, patience))?;
        held(snapshot::unsent(&self.sessions.lock_ignore_poison(), &*self.outside).len())?;
        let orphans: Vec<SessionId> = {
            let sessions = self.sessions.lock_ignore_poison();
            sessions.orphans.iter().map(|orphan| orphan.id.clone()).collect()
        };
        held(orphans.iter().filter(|id| self.trash_orphan(id).is_err()).count())?;
        self.ask_all(&Event::EndIfSaved, patience);
        held(self.sessions.lock_ignore_poison().live.len())
    }

    /// Stops every session where it stands and takes no more, for "Delete all Cmdr data".
    pub(crate) fn close(&self) {
        self.is_closed.store(true, Ordering::SeqCst);
        for live in self.sessions.lock_ignore_poison().live.values() {
            let _ = live.tx.send(Msg::Close); // one that just ended is closed
        }
        self.chores.notify_one();
    }
}

/// A new operation log entry's id, before there's an entry.
pub(crate) fn fresh_log_entry() -> LogEntryId {
    LogEntryId::try_from(cmdr_operation_log::new_operation_id().as_str().to_owned())
        .expect("an operation id is a UUID, which is letters, digits, and hyphens")
}
