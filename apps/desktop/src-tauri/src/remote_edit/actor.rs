//! One editing session, running: its queue, its state, and the effects it asks for.
//!
//! **One task per session, one message at a time.** What touches the session's own files (the record,
//! a read, a snapshot, a replaced copy, the ending) runs right here, in order, so none of it can meet
//! another. An upload, a download, a check, a timer, and starting an app run beside it and answer with
//! a message. An effect answered here is told to the session before the next message is read, so
//! nobody ever finds a session halfway through its ending.

mod answers;
mod place;

use std::collections::VecDeque;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use cmdr_fs::app_path::app_text::read_on_volume;
use cmdr_fs::ignore_poison::IgnorePoison;
use cmdr_operation_log::types::{Initiator, OperationId};
use cmdr_operation_log::writer::EditOriginal;
use cmdr_operations::{EditEntry, OriginalLook, SaveBack, SaveOutcome, SaveProgress};
use cmdr_remote_edit::{
    ContentHash, CopyTrouble, Effect, EndAnswer, Event, LocalName, LogEntryId, OpenAnswer, OriginalState, ReadAnswer,
    Refusal, ReloadAnswer, ReloadFrom, ServerCheck, Session, SessionId, Status, Ticket, UploadAnswer, UploadSource,
    UploadTarget,
};
use tauri::async_runtime::{JoinHandle, spawn, spawn_blocking};
use tokio::sync::mpsc::{UnboundedReceiver, UnboundedSender};

use self::answers::{answer_of, refusal_of};
use super::LOG_TARGET;
use super::host::{Host, fresh_log_entry};
use super::outside::{Held, News};
use super::platform::{self, Stamp};
use super::server::{self, NotRead, ServerNow, ServerPlace, ServerRead, SessionEnd};
use super::sessions::{Finished, Msg, OpenRequest};
use super::snapshot;
use super::wire::{RemoteEditNotOpened, RemoteEditOpenEnded, RemoteEditOpenOutcome};

/// How often a running upload says how far it is.
const PROGRESS_EVERY: Duration = Duration::from_millis(150);

type Ev = Event<OriginalLook>;

pub(crate) struct Actor {
    host: Arc<Host>,
    key: u64,
    id: SessionId,
    session: Session<OriginalLook>,
    tx: UnboundedSender<Msg>,
    /// Who waits for the working copy.
    requests: Vec<OpenRequest>,
    watch: Option<Held>,
    /// The copy as it lay when its newest content was read: still the same, and nobody saved since.
    read_as: Option<Stamp>,
    timer: Option<JoinHandle<()>>,
    /// The upload that's going, once the engine named it, and whether it's to be canceled by then.
    upload: Arc<Mutex<Going>>,
    /// Ends the reads with the session.
    end: SessionEnd,
    /// Asks for a server that nothing will say is back, while the session waits for it.
    awaiting: Option<JoinHandle<()>>,
    /// When what the session knows its place by was looked at. An earlier look that arrives later is stale.
    place_seen_at: Option<Instant>,
    /// What an undo after the end goes by, while there's something to undo.
    undoable: Option<Finished>,
}

#[derive(Default)]
struct Going {
    operation: Option<(Ticket, OperationId)>,
}

impl Actor {
    pub(crate) fn new(
        host: Arc<Host>,
        key: u64,
        id: SessionId,
        session: Session<OriginalLook>,
        tx: UnboundedSender<Msg>,
        requests: Vec<OpenRequest>,
    ) -> Self {
        Self {
            host,
            key,
            id,
            session,
            tx,
            requests,
            watch: None,
            read_as: None,
            timer: None,
            upload: Arc::default(),
            end: SessionEnd::default(),
            awaiting: None,
            place_seen_at: None,
            undoable: None,
        }
    }

    pub(crate) async fn run(mut self, mut inbox: UnboundedReceiver<Msg>) {
        while let Some(msg) = inbox.recv().await {
            if matches!(msg, Msg::Close) {
                break;
            }
            self.take(msg).await;
            if self.session.status() == Status::Ended {
                break;
            }
        }
        self.end.token().cancel();
        for running in [self.timer.take(), self.awaiting.take()].into_iter().flatten() {
            running.abort();
        }
        self.watch = None;
        self.retire();
        // Nobody can send any more. Who opened the file while it ended gets a session of their own.
        inbox.close();
        while let Ok(msg) = inbox.try_recv() {
            if let Msg::Open(request) = msg {
                let _ = self.host.again.send(request); // it lives as long as the host
            }
        }
    }

    /// From here on nobody can reach the session. Again is nothing.
    fn retire(&mut self) {
        self.host.retire(self.key, self.undoable.take());
    }

    async fn take(&mut self, msg: Msg) {
        match msg {
            Msg::New(effects) => {
                let store = self.host.store.clone();
                let id = self.id.clone();
                if let Err(e) = blocking(move || store.create(&id)).await {
                    log::warn!(target: LOG_TARGET, "couldn't make a session's folder: {:?}", e.kind());
                    self.not_opened(Some(RemoteEditNotOpened::Unreadable)).await;
                    return;
                }
                self.run_effects(effects).await;
            }
            Msg::Found(effects) => {
                self.run_effects(effects).await;
                if self.session.status() != Status::Ended {
                    if !self.start_watching().await {
                        log::warn!(target: LOG_TARGET, "a kept working copy can't be watched");
                    }
                    // For a save between the launch's look and the watch.
                    self.tell(Event::CopyTouched).await;
                }
            }
            Msg::Event(event) => self.tell(event).await,
            Msg::Touched => {
                // ❗ On macOS a clone is news about the file it's made from (`Create`, 27.2), so every snapshot
                // would be the next touch. Only what certainly isn't a save is dropped.
                if !self.is_copy_as_read().await {
                    self.tell(Event::CopyTouched).await;
                }
            }
            Msg::CheckCopy(checked) => {
                self.check_copy().await;
                self.host.heard(self.key);
                let _ = checked.send(()); // whoever asked may have stopped waiting
            }
            Msg::LandedIn(now, seen_at) => self.landed_in(now, seen_at).await,
            Msg::PlaceMoved(moved) => self.somebody_landed(moved).await,
            Msg::Open(request) => self.open_again(request).await,
            Msg::Looked { listed, server } => {
                if let Some(now) = &server {
                    self.seen_at(now.place.clone()).await;
                }
                self.reopen(listed, server).await;
            }
            Msg::Downloaded(read) => self.downloaded(read).await,
            Msg::Fetched {
                reload,
                instead_of,
                read,
            } => {
                let answer = match read {
                    Ok(read) => {
                        self.seen_at(read.place.clone()).await;
                        self.replace_copy(instead_of, Some(read)).await
                    }
                    Err(why) => ReloadAnswer::NotReplaced(refusal_of(why)),
                };
                self.tell(Event::CopyReloaded { reload, answer }).await;
            }
            Msg::WentBack(look) => {
                let entry = self.session.log_entry().cloned();
                let originals = self.host.originals.clone();
                let holds = blocking(move || {
                    let kept = entry.and_then(|entry| originals.find(&entry));
                    let kept = kept.ok_or_else(|| io::Error::from(io::ErrorKind::NotFound))?;
                    ContentHash::of_reader(cmdr_fs::disk::open(kept)?)
                })
                .await;
                // Gone already: then the next save finds a changed file, and asks.
                if let Ok((holds, _)) = holds {
                    let next_entry = fresh_log_entry();
                    self.tell(Event::UndoneElsewhere {
                        look,
                        holds,
                        next_entry,
                    })
                    .await;
                }
            }
            Msg::Asked(event, heard) => {
                self.tell(event).await;
                self.host.heard(self.key);
                let _ = heard.send(()); // whoever asked may have stopped waiting
            }
            Msg::Close => {}
        }
    }

    /// Whether the copy is certainly still the one last read. Never where a stamp proves nothing.
    async fn is_copy_as_read(&mut self) -> bool {
        let now = stamp_of(self.copy_path()).await;
        now.is_some() && now == self.read_as
    }

    /// Reads the copy unless it's certainly the one last read, so the books say whether there's a save the watcher
    /// hasn't told of yet.
    async fn check_copy(&mut self) {
        if !self.session.may_have_unsent() {
            if self.is_copy_as_read().await {
                return;
            }
            // ❗ First: an app may be halfway through its save, so what's found goes up after a quiet second.
            self.tell(Event::CopyTouched).await;
        }
        self.tell(Event::LookNow).await;
    }

    /// Steps the session, and runs what it asks for, answers given on the spot included.
    async fn tell(&mut self, event: Ev) {
        let mut events = VecDeque::from([event]);
        while let Some(event) = events.pop_front() {
            let settings = self.host.settings();
            let (next, effects) = self.session.clone().step(event, self.host.outside.now(), &settings);
            let has_moved = next != self.session;
            if next.attributes_unsure() && !self.session.attributes_unsure() && next.is_stopping() {
                self.host
                    .outside
                    .tell(News::LastSaveUnsure(snapshot::unsure(&next, &*self.host.outside)));
            }
            self.session = next;
            if self.session.status() != Status::Ended {
                let entry = self.session.log_entry().filter(|_| self.session.has_undoable_entry());
                let volume = self.session.file().map(|file| file.volume.clone());
                self.undoable = entry.cloned().zip(volume).map(|(log_entry, volume)| Finished {
                    volume,
                    place: self.session.place().cloned(),
                    log_entry,
                });
            }
            if !self.session.awaits_server()
                && let Some(asking) = self.awaiting.take()
            {
                asking.abort();
            }
            if self.session.status() == Status::Ended {
                // Before its last effects, so nobody finds a session that's over.
                self.retire();
            } else if has_moved {
                self.host.update(self.key, &self.session);
            }
            for effect in effects {
                events.extend(self.run_effect(effect).await);
            }
        }
    }

    async fn run_effects(&mut self, effects: Vec<Effect<OriginalLook>>) {
        let mut answers = Vec::new();
        for effect in effects {
            answers.extend(self.run_effect(effect).await);
        }
        for answer in answers {
            self.tell(answer).await;
        }
    }

    /// Runs one effect, and answers with the event it's answered by, if that's known right away.
    async fn run_effect(&mut self, effect: Effect<OriginalLook>) -> Option<Ev> {
        let (store, id, originals) = (self.host.store.clone(), self.id.clone(), self.host.originals.clone());
        match effect {
            Effect::SaveRecord => {
                let session = self.session.clone();
                if let Err(e) = blocking(move || store.save(&id, &session)).await {
                    // The copy is on disk all the same; a crash now may read an upload of ours as a conflict.
                    log::warn!(target: LOG_TARGET, "couldn't save a session's record: {:?}", e.kind());
                }
                None
            }
            Effect::Download => {
                self.download();
                None
            }
            Effect::DiscardFolder => {
                self.watch = None;
                let end = self.end.clone();
                let discarded = blocking(move || {
                    // ❗ First: a download that makes its file while the folder goes would keep it.
                    end.reached();
                    store.discard(&id)
                });
                if let Err(e) = discarded.await {
                    log::info!(target: LOG_TARGET, "a stopped download's folder stays until the next launch: {:?}", e.kind());
                }
                None
            }
            Effect::KeepOriginal { log_entry, holds } => {
                let copy = self.copy_path()?;
                let kept = blocking(move || originals.keep(&log_entry, &copy, holds)).await;
                kept.is_err().then_some(Event::OriginalGone)
            }
            Effect::MoveOriginal { from, to } => {
                let moved = blocking(move || originals.move_to(&from, &to)).await;
                moved.is_err().then_some(Event::OriginalGone)
            }
            Effect::ReleaseOriginal { log_entry } => {
                let now = self.host.outside.now();
                // One without a marker starts its hours when it's next looked at.
                let _ = blocking(move || originals.release(&log_entry, now)).await;
                self.host.chores_moved();
                None
            }
            Effect::ClearOriginal { log_entry } => {
                let _ = blocking(move || {
                    originals.clear(&log_entry);
                    Ok(())
                })
                .await; // clearing can't fail
                None
            }
            Effect::OpenInApp => {
                self.open_in_apps();
                None
            }
            Effect::ArmTimer { timer, after } => {
                if let Some(old) = self.timer.take() {
                    old.abort();
                }
                let (sleep, tx) = (self.host.outside.after(after), self.tx.clone());
                self.timer = Some(spawn(async move {
                    sleep.await;
                    let _ = tx.send(Msg::Event(Event::QuietPeriodOver { timer })); // the session may be over
                }));
                None
            }
            Effect::ReadCopy { read, keep } => {
                let name = self.local_name()?;
                // Both before the read: a save during it shows, and a long one doesn't make a fresh stamp look old.
                let now = Duration::from_millis(self.host.outside.now().0);
                let stamp = stamp_of(self.copy_path()).await;
                let read_copy = blocking(move || Ok(store.read_copy(&id, &name, read, keep))).await;
                // ❗ A read that broke answers too: a stop waits for it.
                let answer = read_copy.unwrap_or(ReadAnswer::Trouble(CopyTrouble::Unreadable));
                let is_read = matches!(answer, ReadAnswer::Holds { .. });
                self.read_as = stamp.filter(|stamp| is_read && stamp.tells_later_writes(now));
                Some(Event::CopyRead { read, answer })
            }
            Effect::DropSnapshot { snapshot } => {
                // The next launch removes what's left.
                let _ = blocking(move || store.drop_snapshot(&id, snapshot)).await;
                None
            }
            Effect::StartUpload { upload, source, target } => self.start_upload(upload, source, target).await,
            Effect::CancelUpload { upload } => {
                let going = self.upload.lock_ignore_poison().operation.clone();
                if let (Some((ticket, operation)), Some(engine)) = (going, self.host.outside.operations())
                    && ticket == upload
                {
                    engine.cancel_operation(&operation);
                }
                None
            }
            Effect::AwaitServer => {
                self.await_server();
                None
            }
            Effect::CheckServer { check } => {
                self.check_server(check);
                None
            }
            Effect::ReloadCopy {
                reload,
                from,
                instead_of,
            } => match from {
                ReloadFrom::Server => {
                    self.fetch(reload, instead_of);
                    None
                }
                ReloadFrom::Original(entry) => {
                    let answer = self.bring_in_original(entry, instead_of).await;
                    Some(Event::CopyReloaded { reload, answer })
                }
            },
            Effect::EndSession { end, saved, how } => {
                let name = self.local_name()?;
                let outside = Arc::clone(&self.host.outside);
                let answer = blocking(move || Ok(store.end(&id, &name, saved, how, &|path| outside.trash(path)))).await;
                let answer = answer.unwrap_or(EndAnswer::NotEnded(Refusal::Other));
                Some(Event::EndAnswered { end, answer })
            }
            Effect::Notify(notice) => {
                let notice = snapshot::notice(&self.id, &self.session, notice);
                self.host.outside.tell(News::Notice(self.id.clone(), notice));
                None
            }
        }
    }

    // ── Opening ─────────────────────────────────────────────────────────────────────────────────

    fn download(&self) {
        let Some(place) = self.server_file() else {
            let _ = self
                .tx
                .send(Msg::Downloaded(Err(Some(RemoteEditNotOpened::ServerAway)))); // our own inbox
            return;
        };
        let (host, key, tx, end) = (Arc::clone(&self.host), self.key, self.tx.clone(), self.end.clone());
        let id = self.id.clone();
        let turns = self.session.file().map(|file| host.download_turns(&file.volume));
        spawn(async move {
            let turn = async {
                match turns {
                    Some(turns) => turns.acquire_owned().await.ok(),
                    None => None,
                }
            };
            let _turn = tokio::select! {
                biased;
                () = end.token().cancelled() => {
                    let _ = tx.send(Msg::Downloaded(Err(None))); // the session may be over
                    return;
                }
                turn = turn => turn,
            };
            let store = host.store.clone();
            let read = match blocking(move || store.incoming(&id)).await {
                Ok(into) => {
                    let for_bytes = Arc::clone(&host);
                    let on_bytes = Arc::new(move |done, total| for_bytes.download_moved(key, done, total));
                    server::read(&place, Some(&into), &end, on_bytes).await
                }
                Err(_) => Err(Some(RemoteEditNotOpened::Unreadable)),
            };
            let _ = tx.send(Msg::Downloaded(read)); // the session may be over
        });
    }

    async fn downloaded(&mut self, read: Result<ServerRead, NotRead>) {
        let read = match read {
            Ok(read) => read,
            Err(why) => return self.not_opened(why).await,
        };
        let Some(name) = self.local_name() else { return };
        let (store, id, outside) = (self.host.store.clone(), self.id.clone(), Arc::clone(&self.host.outside));
        let accepted = blocking(move || {
            let incoming = store.incoming_path(&id);
            // Before anything can open it.
            outside.mark_downloaded(&incoming);
            store.accept_download(&id, &name)
        })
        .await;
        let is_good = matches!(accepted, Ok((hash, _)) if hash == read.hash);
        if !is_good || !self.start_watching().await {
            log::warn!(target: LOG_TARGET, "a downloaded working copy can't be used");
            return self.not_opened(Some(RemoteEditNotOpened::Unreadable)).await;
        }
        self.seen_at(read.place.clone()).await;
        let bytes = accepted.map_or(0, |(_, bytes)| bytes);
        let (look, hash) = (read.look, read.hash);
        let opened = Event::Opened(OpenAnswer::Ready { look, hash, bytes });
        if let Err(e) = self.save_as_if(opened.clone()).await {
            return self.not_opened(Some(server::local_trouble(&e))).await;
        }
        self.tell(opened).await;
    }

    /// Writes the record as `event` will leave it, before anything it asks for runs. ❗ The one at an open has to
    /// be on disk before an app has the copy: the record so far says that nobody has seen it.
    async fn save_as_if(&mut self, event: Ev) -> io::Result<()> {
        let (next, _) = self
            .session
            .clone()
            .step(event, self.host.outside.now(), &self.host.settings());
        let (store, id) = (self.host.store.clone(), self.id.clone());
        blocking(move || store.save(&id, &next)).await
    }

    async fn not_opened(&mut self, why: NotRead) {
        if let Some(why) = why {
            for request in std::mem::take(&mut self.requests) {
                let outcome = RemoteEditOpenOutcome::NotOpened { why: why.clone() };
                self.host.outside.tell(News::OpenEnded(open_ended(&request, outcome)));
            }
        }
        self.tell(Event::Opened(OpenAnswer::NotOpened)).await;
    }

    /// Hands the working copy to everyone who asked for it.
    fn open_in_apps(&mut self) {
        let Some(copy) = self.copy_path() else { return };
        for request in std::mem::take(&mut self.requests) {
            let (copy, outside) = (copy.clone(), Arc::clone(&self.host.outside));
            let ended = open_ended(&request, RemoteEditOpenOutcome::Opened);
            spawn(async move {
                let outcome = (request.launch)(copy).await;
                outside.tell(News::OpenEnded(RemoteEditOpenEnded { outcome, ..ended }));
            });
        }
    }

    async fn open_again(&mut self, request: OpenRequest) {
        let listed = request.listed;
        self.requests.push(request);
        let is_clean = self.session.status() != Status::Opening && !self.session.may_have_unsent();
        let Some(place) = self.server_file().filter(|_| is_clean) else {
            return self.reopen(listed, None).await;
        };
        let tx = self.tx.clone();
        spawn(async move {
            // A server that's away, or a file that's gone: the copy opens as it is.
            let server = server::look(&place).await.ok();
            let _ = tx.send(Msg::Looked { listed, server }); // the session may be over
        });
    }

    async fn reopen(&mut self, listed: bool, server: Option<ServerNow>) {
        let copy = self.copy_path();
        let bytes = blocking(move || {
            let copy = copy.ok_or_else(|| io::Error::from(io::ErrorKind::NotFound))?;
            Ok(cmdr_fs::disk::metadata(copy)?.len())
        })
        .await
        .unwrap_or(0);
        self.tell(Event::Reopened {
            listed,
            bytes,
            server: server.map(|now| (now.look, now.bytes)),
            log_entry: fresh_log_entry(),
        })
        .await;
    }

    /// Watches the working copy's folder, since many apps save by putting a new file in its place.
    async fn start_watching(&mut self) -> bool {
        let Some(folder) = self.copy_path().and_then(|copy| copy.parent().map(Path::to_path_buf)) else {
            return false;
        };
        let (outside, tx) = (Arc::clone(&self.host.outside), self.tx.clone());
        let on_touch = Box::new(move || {
            let _ = tx.send(Msg::Touched); // the session may be over
        });
        let watch = blocking(move || Ok(outside.watch(&folder, on_touch))).await;
        self.watch = watch.ok().flatten();
        self.watch.is_some()
    }

    // ── The server ──────────────────────────────────────────────────────────────────────────────

    /// Where the file is, `None` while nothing serves it.
    fn server_file(&self) -> Option<ServerPlace> {
        let file = self.session.file()?;
        Some(ServerPlace {
            outside: Arc::clone(&self.host.outside),
            path: read_on_volume(&file.path).ok()?,
            drive: self.host.outside.volume(&file.volume)?,
            volume_id: file.volume.clone(),
            known: self.session.place().cloned(),
        })
    }

    async fn start_upload(
        &mut self,
        upload: Ticket,
        source: UploadSource,
        target: UploadTarget<OriginalLook>,
    ) -> Option<Ev> {
        let ended = |answer| Some(Event::UploadEnded { upload, answer });
        let file = self.session.file()?.clone();
        let (Some(engine), Ok(path)) = (self.host.outside.operations(), read_on_volume(&file.path)) else {
            return ended(UploadAnswer::ServerAway);
        };
        let puts_original_back = matches!(source, UploadSource::Original(_));
        let local = match &source {
            UploadSource::Snapshot(read) => self.host.store.snapshot_path(&self.id, *read),
            UploadSource::Original(entry) => {
                let (originals, entry) = (self.host.originals.clone(), entry.clone());
                match blocking(move || Ok(originals.find(&entry))).await.ok().flatten() {
                    Some(kept) => kept,
                    None => return ended(UploadAnswer::SourceGone),
                }
            }
        };
        let progress = self.progress_of(upload);
        let started = match target {
            UploadTarget::Over(over) => engine.save_back(
                SaveBack {
                    volume_id: file.volume.clone(),
                    path,
                    snapshot: local,
                    over: self.knowing_what_it_held(over),
                    place: self.session.place().cloned(),
                    entry: self.edit_entry(puts_original_back),
                },
                progress,
            ),
            UploadTarget::NewFile => {
                let was = self.session.last_known().copied();
                let place = self.session.place().cloned();
                engine.save_beside(file.volume.clone(), path, was, place, local, progress)
            }
        };
        self.upload.lock_ignore_poison().operation = Some((upload, started.operation_id.clone()));
        let (tx, going) = (self.tx.clone(), Arc::clone(&self.upload));
        let is_new_file = matches!(target, UploadTarget::NewFile);
        let server_file = self.server_file();
        spawn(async move {
            // Cut off before it could say how it ended: the app is quitting, and nobody knows.
            let outcome = started.ended().await;
            going.lock_ignore_poison().operation = None;
            if let Some(SaveOutcome::Landed(landed)) = &outcome
                && let Some(place) = &landed.place
            {
                let _ = tx.send(Msg::LandedIn(place.clone(), landed.place_seen_at)); // the session may be over
            }
            if let (Some(SaveOutcome::OriginalChanged { now: Some(now) }), Some(place)) = (&outcome, &server_file) {
                place.tell_panes_if_new(*now, None);
            }
            let answer = outcome.map_or(UploadAnswer::ServerAway, |outcome| {
                answer_of(outcome, &file, is_new_file)
            });
            let _ = tx.send(Msg::Event(Event::UploadEnded { upload, answer })); // the session may be over
        });
        None
    }

    /// `over`, with what the file held where the session read or wrote that very one: a version that only a
    /// question showed is known by its look alone.
    fn knowing_what_it_held(&self, over: OriginalLook) -> OriginalLook {
        let held = self.session.last_known_content();
        match held.filter(|_| self.session.last_known() == Some(&over)) {
            Some(held) => over.holding(*held.as_blake3()),
            None => over,
        }
    }

    fn edit_entry(&self, puts_original_back: bool) -> Option<EditEntry> {
        let original = match self.session.original()? {
            OriginalState::Kept => EditOriginal::Kept,
            OriginalState::TooBig => EditOriginal::TooBig,
            OriginalState::Off => EditOriginal::Off,
            OriginalState::Gone => EditOriginal::NoLongerKept,
        };
        Some(EditEntry {
            op_id: OperationId::from_wire(self.session.log_entry()?.as_str()),
            initiator: Initiator::User,
            original,
            puts_original_back,
        })
    }

    /// Tells the session how far its upload is, now and then: a chunk each is more than anyone reads.
    fn progress_of(&self, upload: Ticket) -> Arc<dyn Fn(SaveProgress) + Send + Sync> {
        let (tx, last) = (self.tx.clone(), Mutex::new(None::<Instant>));
        let (host, key) = (Arc::clone(&self.host), self.key);
        Arc::new(move |progress| {
            host.server_away(key, progress == SaveProgress::WaitingForServer);
            let SaveProgress::Uploading { done, total } = progress else {
                return;
            };
            let mut last = last.lock_ignore_poison();
            if done < total && last.is_some_and(|last| last.elapsed() < PROGRESS_EVERY) {
                return;
            }
            *last = Some(Instant::now());
            let _ = tx.send(Msg::Event(Event::UploadProgressed { upload, done, total })); // the session may be over
        })
    }

    fn check_server(&self, check: Ticket) {
        let (server_file, tx, end) = (self.server_file(), self.tx.clone(), self.end.clone());
        spawn(async move {
            let read = match &server_file {
                Some(place) => server::read(place, None, &end, Arc::new(|_, _| {})).await,
                None => Err(Some(RemoteEditNotOpened::ServerAway)),
            };
            if let Ok(ServerRead { place: Some(place), .. }) = &read {
                let _ = tx.send(Msg::Event(Event::PlaceSeen(place.clone()))); // the session may be over
            }
            let answer = match read {
                Ok(ServerRead { look, hash, .. }) => ServerCheck::Holds { look, hash },
                Err(Some(RemoteEditNotOpened::ServerAway)) => ServerCheck::ServerAway,
                Err(_) => ServerCheck::Unreadable,
            };
            let _ = tx.send(Msg::Event(Event::ServerChecked { check, answer })); // the session may be over
        });
    }

    // ── Replacing the working copy ──────────────────────────────────────────────────────────────

    fn fetch(&self, reload: Ticket, instead_of: ContentHash) {
        let (server_file, tx, end) = (self.server_file(), self.tx.clone(), self.end.clone());
        let (store, id) = (self.host.store.clone(), self.id.clone());
        let known = self.session.last_known().copied();
        spawn(async move {
            let read = match (&server_file, blocking(move || store.incoming(&id)).await) {
                (Some(place), Ok(into)) => server::read(place, Some(&into), &end, Arc::new(|_, _| {})).await,
                (None, _) => Err(Some(RemoteEditNotOpened::ServerAway)),
                (_, Err(_)) => Err(Some(RemoteEditNotOpened::Unreadable)),
            };
            if let (Ok(read), Some(place)) = (&read, &server_file) {
                place.tell_panes_if_new(read.look, known);
            }
            let fetched = Msg::Fetched {
                reload,
                instead_of,
                read,
            };
            let _ = tx.send(fetched); // the session may be over
        });
    }

    async fn bring_in_original(&mut self, entry: LogEntryId, instead_of: ContentHash) -> ReloadAnswer<OriginalLook> {
        let (store, originals, id) = (self.host.store.clone(), self.host.originals.clone(), self.id.clone());
        let brought = blocking(move || {
            let kept = originals
                .find(&entry)
                .ok_or_else(|| io::Error::from(io::ErrorKind::NotFound))?;
            let mut from = cmdr_fs::disk::open(kept)?;
            let mut to = cmdr_fs::private_file::create_new(&store.incoming(&id)?)?;
            io::copy(&mut from, &mut to)?;
            to.sync_all()
        })
        .await;
        match brought {
            Ok(()) => self.replace_copy(instead_of, None).await,
            Err(_) => ReloadAnswer::NotReplaced(Refusal::Other),
        }
    }

    /// What's in `incoming` takes the place of the working copy that holds `instead_of`: the server's version,
    /// or the original.
    async fn replace_copy(
        &mut self,
        instead_of: ContentHash,
        from_server: Option<ServerRead>,
    ) -> ReloadAnswer<OriginalLook> {
        let Some(name) = self.local_name() else {
            return ReloadAnswer::NotReplaced(Refusal::Other);
        };
        let (store, id, outside) = (self.host.store.clone(), self.id.clone(), Arc::clone(&self.host.outside));
        let replaced = blocking(move || {
            outside.mark_downloaded(&store.incoming_path(&id));
            Ok(store.replace_copy(&id, &name, instead_of, &|path| outside.trash(path)))
        })
        .await;
        match (replaced, from_server) {
            (Ok(Ok(hash)), Some(read)) if hash == read.hash => ReloadAnswer::FromServer { look: read.look, hash },
            (Ok(Ok(hash)), None) => ReloadAnswer::FromOriginal { hash },
            (Ok(Err(it_stays)), _) => it_stays,
            (Ok(Ok(_)), Some(_)) | (Err(_), _) => ReloadAnswer::NotReplaced(Refusal::Other),
        }
    }

    // ── Small ones ──────────────────────────────────────────────────────────────────────────────

    fn local_name(&self) -> Option<LocalName> {
        self.session.local_name().cloned()
    }

    fn copy_path(&self) -> Option<PathBuf> {
        Some(self.host.store.copy_path(&self.id, self.session.local_name()?))
    }
}

async fn stamp_of(copy: Option<PathBuf>) -> Option<Stamp> {
    let copy = copy?;
    let stamp = blocking(move || Ok(platform::stamp(&cmdr_fs::disk::symlink_metadata(copy)?)));
    stamp.await.ok().flatten()
}

/// Runs `work` off the async threads. A panic in it is an error like any other.
async fn blocking<T: Send + 'static>(work: impl FnOnce() -> io::Result<T> + Send + 'static) -> io::Result<T> {
    spawn_blocking(work)
        .await
        .unwrap_or_else(|_| Err(io::Error::from(io::ErrorKind::Other)))
}

fn open_ended(request: &OpenRequest, outcome: RemoteEditOpenOutcome) -> RemoteEditOpenEnded {
    RemoteEditOpenEnded {
        volume_id: request.volume_id.clone(),
        path: request.path.wire().into_owned(),
        file_name: snapshot::shown_name(&request.path),
        place: snapshot::place(&request.volume_id, &request.path),
        outcome,
    }
}
