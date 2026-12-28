//! A server for the cells about several deletes on their way at once: it notes what reaches it, holds
//! each delete's answer until a cell lets it go, and loses its connection on request.

use std::collections::{BTreeMap, BTreeSet};
use std::future::Future;
use std::pin::Pin;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use cmdr_fs::app_path::{AppPath, AppPathBuf, PathFlavor};
use cmdr_fs::entry::FileEntry;
use cmdr_fs::ignore_poison::IgnorePoison;
use cmdr_fs::testing::{test_volume_id, wait_until_async};
use cmdr_fs::volume::{BackendKind, ConnectionState, EntryKind, InMemoryVolume, LaneKey, Volume, VolumeError};
use cmdr_operation_log::store::{open_read_connection, read_operation_items};
use cmdr_operation_log::types::{EntryType, ExecutionStatus, Initiator, OpKind, OperationId};
use tokio::sync::watch;
use tokio_util::sync::CancellationToken;

use super::volume_walker::delete_volume_files_with_progress_inner;
use crate::event_sinks::CollectorEventSink;
use crate::journal;
use crate::outage_slot::OutagePolicy;
use crate::state::WriteOperationState;
use crate::testing::{TestOperationLog, TestOperations};
use crate::types::{WriteOperationConfig, WriteOperationError};

pub(super) const WAIT: Duration = Duration::from_secs(60);
const CADENCE: &[Duration] = &[Duration::from_millis(5), Duration::from_millis(10)];
const VOLUME: &str = "overlapping-deletes";
const OPERATION: &str = "op-overlapping-deletes";

type Fut<'a, T> = Pin<Box<dyn Future<Output = T> + Send + 'a>>;

/// What a delete comes to once its answer is let go.
#[derive(Debug, Clone)]
pub(super) enum Comes {
    /// This refusal, with the file still there.
    To(VolumeError),
    /// To no answer in time, on a session that stays up. `went`: the server did it all the same.
    ToNoAnswer { went: bool },
    /// To a dropped session, which takes everything else on its way along. `went`: as above.
    ToADrop { went: bool },
}

struct Wire {
    up: bool,
    /// Whether a reconnect gets through.
    reachable: bool,
    generation: u64,
    /// Whether deletes wait for [`Server::let_go`].
    holds: bool,
    /// Whether questions are heard and never answered.
    silent: bool,
    let_go: BTreeSet<String>,
}

pub(super) struct Server {
    inner: Arc<InMemoryVolume>,
    wire: watch::Sender<Wire>,
    /// What each path's next deletes come to, in order. Nothing left: it goes.
    comes: Mutex<BTreeMap<String, Vec<Comes>>>,
    /// Refuses a delete as in use while another is on its way, as a server that locks to delete does.
    one_at_a_time: bool,
    /// Drops the connection when more deletes than this are on their way.
    carries: Option<usize>,
    /// How long a delete takes to answer.
    round_trip: Duration,
    /// Every delete that reached it, in order.
    sent: Mutex<Vec<String>>,
    /// Every question about one entry, in order.
    asked: Mutex<Vec<String>>,
    /// Runs as a path is asked about, once.
    #[allow(clippy::type_complexity, reason = "one hook, named by its path")]
    on_question: Mutex<Option<(String, Box<dyn FnOnce() + Send>)>>,
    /// Runs as the delete with this number (from 0) reaches the server.
    #[allow(clippy::type_complexity, reason = "one hook, named by its number")]
    on_delete: Mutex<Option<(usize, Box<dyn FnOnce() + Send>)>>,
    /// Files another client takes right as their first delete comes in, and whether it has.
    vanishing: Mutex<BTreeMap<String, bool>>,
    /// How many deletes had reached it when it first refused one for good.
    first_refusal: Mutex<Option<usize>>,
    /// The files a delete of which never got its answer.
    unanswered: Mutex<BTreeSet<String>>,
    on_its_way: AtomicUsize,
    pub(super) most_at_once: AtomicUsize,
    pub(super) dials: AtomicUsize,
    /// A folder that's a link by now, and where it leads.
    link: Mutex<Option<(String, String)>>,
}

pub(super) fn at(path: &str) -> AppPathBuf {
    AppPathBuf::parse(path, PathFlavor::Posix).expect("a plain path")
}

fn dropped() -> VolumeError {
    VolumeError::DeviceDisconnected("the test dropped it".into())
}

impl Server {
    /// Holds `files` (their folders come along), each four bytes long.
    pub(super) async fn with(files: &[&str], at_once: usize) -> Self {
        let inner = InMemoryVolume::new("Testnas")
            .with_backend_kind(BackendKind::Sftp)
            .with_links()
            .with_concurrent_deletes(at_once);
        for file in files {
            for (cut, _) in file.match_indices('/').skip(1) {
                if !inner.exists(&at(&file[..cut])).await {
                    inner.create_directory(&at(&file[..cut])).await.expect("mkdir");
                }
            }
            inner.create_file(&at(file), b"four").await.expect("seed");
        }
        Self {
            inner: Arc::new(inner),
            wire: watch::Sender::new(Wire {
                up: true,
                reachable: false,
                generation: 1,
                holds: false,
                silent: false,
                let_go: BTreeSet::new(),
            }),
            comes: Mutex::default(),
            one_at_a_time: false,
            carries: None,
            round_trip: Duration::ZERO,
            sent: Mutex::default(),
            asked: Mutex::default(),
            on_question: Mutex::default(),
            on_delete: Mutex::default(),
            vanishing: Mutex::default(),
            first_refusal: Mutex::default(),
            unanswered: Mutex::default(),
            on_its_way: AtomicUsize::new(0),
            most_at_once: AtomicUsize::new(0),
            dials: AtomicUsize::new(0),
            link: Mutex::default(),
        }
    }

    pub(super) fn holding(self) -> Self {
        self.wire.send_modify(|wire| wire.holds = true);
        self
    }

    pub(super) fn one_at_a_time(mut self) -> Self {
        self.one_at_a_time = true;
        self
    }

    /// Hangs up on more than `most` deletes at once, with none of them done.
    pub(super) fn carrying(mut self, most: usize) -> Self {
        self.carries = Some(most);
        self
    }

    /// Every delete takes `round_trip`, on tokio's clock: for a `start_paused` cell.
    pub(super) fn far_away(mut self, round_trip: Duration) -> Self {
        self.round_trip = round_trip;
        self
    }

    /// The next delete of `path` comes to this; one after the other when said more than once.
    pub(super) fn comes(self, path: &str, what: Comes) -> Self {
        self.comes
            .lock_ignore_poison()
            .entry(path.to_owned())
            .or_default()
            .push(what);
        self
    }

    pub(super) fn let_go(&self, path: &str) {
        self.wire.send_modify(|wire| {
            wire.let_go.insert(path.to_owned());
        });
    }

    pub(super) fn let_all_go(&self) {
        self.wire.send_modify(|wire| wire.holds = false);
    }

    /// Hears every question from here on, and answers none.
    pub(super) fn fall_silent(&self) {
        self.wire.send_modify(|wire| wire.silent = true);
    }

    /// Cuts everything that's on its way.
    pub(super) fn drop_connection(&self) {
        self.wire.send_modify(|wire| wire.up = false);
    }

    /// Lets the next reconnect through.
    pub(super) fn come_back(&self) {
        self.wire.send_modify(|wire| wire.reachable = true);
    }

    pub(super) fn is_up(&self) -> bool {
        self.wire.borrow().up
    }

    pub(super) fn sent(&self) -> Vec<String> {
        self.sent.lock_ignore_poison().clone()
    }

    pub(super) fn asked(&self) -> Vec<String> {
        self.asked.lock_ignore_poison().clone()
    }

    pub(super) fn forget_questions(&self) {
        self.asked.lock_ignore_poison().clear();
    }

    pub(super) fn when_asked_about(&self, path: &str, act: impl FnOnce() + Send + 'static) {
        *self.on_question.lock_ignore_poison() = Some((path.to_owned(), Box::new(act)));
    }

    pub(super) fn at_delete(&self, number: usize, act: impl FnOnce() + Send + 'static) {
        *self.on_delete.lock_ignore_poison() = Some((number, Box::new(act)));
    }

    /// Another client takes the file at `path` away, or the server did what it never answered.
    pub(super) async fn take_away(&self, path: &str) {
        self.inner.delete(&at(path)).await.expect("it was there");
    }

    pub(super) fn vanishes_at_its_delete(&self, path: &str) {
        self.vanishing.lock_ignore_poison().insert(path.to_owned(), false);
    }

    pub(super) fn vanished(&self, path: &str) -> bool {
        self.vanishing.lock_ignore_poison().get(path) == Some(&true)
    }

    pub(super) fn left_unanswered(&self, path: &str) -> bool {
        self.unanswered.lock_ignore_poison().contains(path)
    }

    pub(super) fn sent_at_the_first_refusal(&self) -> Option<usize> {
        *self.first_refusal.lock_ignore_poison()
    }

    /// Another client saves `bytes` over the file at `path`, a day after it was made.
    pub(super) fn save_over(&self, path: &str, bytes: &[u8]) {
        let tomorrow = std::time::SystemTime::now() + Duration::from_secs(24 * 60 * 60);
        let modified_at = tomorrow.duration_since(std::time::UNIX_EPOCH).expect("after 1970");
        self.inner
            .replace_file_from_outside(&at(path), bytes.to_vec(), modified_at.as_secs());
    }

    pub(super) async fn put(&self, path: &str, bytes: &[u8]) {
        self.inner.create_file(&at(path), bytes).await.expect("a free name");
    }

    /// Another client puts a link to `target` where the folder `folder` was.
    pub(super) async fn swap_for_a_link(&self, folder: &str, target: &str) {
        let aside = format!("{folder} moved away");
        self.inner
            .rename(&at(folder), &at(&aside), false)
            .await
            .expect("moved away");
        self.inner
            .plant_symlink(std::path::Path::new(folder), std::path::Path::new(target));
        *self.link.lock_ignore_poison() = Some((folder.to_owned(), target.to_owned()));
    }

    pub(super) async fn holds(&self, path: &str) -> bool {
        self.inner.exists(&at(path)).await
    }

    /// Those of `files` it still has.
    pub(super) async fn left_of(&self, files: &[&str]) -> Vec<String> {
        let mut left = Vec::new();
        for file in files {
            if self.holds(file).await {
                left.push((*file).to_owned());
            }
        }
        left
    }

    pub(super) async fn has_sent(&self, count: usize) {
        wait_until_async(WAIT, "the deletes to reach the server", || {
            self.sent.lock_ignore_poison().len() >= count
        })
        .await;
    }

    /// Where `path` leads: a server follows a link on the way.
    fn led(&self, path: &AppPath) -> AppPathBuf {
        let text = path.wire().into_owned();
        let led = self
            .link
            .lock_ignore_poison()
            .as_ref()
            .and_then(|(link, target)| Some(format!("{target}/{}", text.strip_prefix(link)?.strip_prefix('/')?)));
        at(&led.unwrap_or(text))
    }

    async fn question(&self, path: &AppPath) -> Result<(), VolumeError> {
        let text = path.wire().into_owned();
        self.asked.lock_ignore_poison().push(text.clone());
        let act = {
            let mut hook = self.on_question.lock_ignore_poison();
            match &*hook {
                Some((about, _)) if *about == text => hook.take(),
                _ => None,
            }
        };
        if let Some((_, act)) = act {
            act();
        }
        if self.wire.borrow().silent {
            std::future::pending::<()>().await;
        }
        if self.is_up() { Ok(()) } else { Err(dropped()) }
    }

    async fn answer_delete(&self, path: &AppPath, beside_another: bool) -> Result<(), VolumeError> {
        let text = path.wire().into_owned();
        let mut wire = self.wire.subscribe();
        let ran_on = wire.borrow_and_update().generation;
        let cut = |wire: &Wire| !wire.up || wire.generation != ran_on;
        // On the wire, where the others are too.
        tokio::task::yield_now().await;
        let too_many = |most: usize| self.on_its_way.load(Ordering::SeqCst) > most;
        // One that comes late mustn't take down the session after its own.
        if !cut(&self.wire.borrow()) && self.carries.is_some_and(too_many) {
            self.drop_connection();
        }
        if !self.round_trip.is_zero() {
            // allowed-test-sleep: a server's distance, on a clock that only a `start_paused` cell moves
            tokio::time::sleep(self.round_trip).await;
        }
        let _ = wire
            .wait_for(|wire| cut(wire) || !wire.holds || wire.let_go.contains(&text))
            .await;
        if cut(&self.wire.borrow()) {
            self.unanswered.lock_ignore_poison().insert(text);
            return Err(dropped());
        }
        if self.one_at_a_time && beside_another {
            return Err(VolumeError::FileInUse(text));
        }
        let comes = {
            let mut comes = self.comes.lock_ignore_poison();
            let next = comes.get_mut(&text).filter(|next| !next.is_empty());
            next.map(|next| next.remove(0))
        };
        let led = self.led(path);
        let vanishes = self
            .vanishing
            .lock_ignore_poison()
            .get_mut(&text)
            .is_some_and(|gone| !std::mem::replace(gone, true));
        if vanishes {
            self.inner.delete(&led).await?;
        }
        match comes {
            None => self.inner.delete(&led).await,
            Some(Comes::To(refusal)) => {
                if matches!(refusal, VolumeError::PermissionDenied { .. }) {
                    let sent = self.sent.lock_ignore_poison().len();
                    self.first_refusal.lock_ignore_poison().get_or_insert(sent);
                }
                Err(refusal)
            }
            Some(Comes::ToNoAnswer { went }) => {
                self.unanswered.lock_ignore_poison().insert(text);
                if went {
                    self.inner.delete(&led).await?;
                }
                Err(VolumeError::ConnectionTimeout("the test never answers".into()))
            }
            Some(Comes::ToADrop { went }) => {
                self.unanswered.lock_ignore_poison().insert(text);
                if went {
                    self.inner.delete(&led).await?;
                }
                self.drop_connection();
                Err(dropped())
            }
        }
    }
}

crate::forward_volume_methods!(impl Volume for Server, inner => every_other_method {
    fn as_any(&self) -> &dyn std::any::Any {
        self
    }
    fn lane_key(&self) -> LaneKey {
        LaneKey::new("overlapping-deletes")
    }
    fn connection_state(&self) -> Option<ConnectionState> {
        Some(if self.is_up() { ConnectionState::Direct } else { ConnectionState::Disconnected })
    }
    fn connection_generation(&self) -> Option<u64> {
        Some(self.wire.borrow().generation)
    }
    fn attempt_reconnect<'a>(&'a self) -> Fut<'a, Result<(), VolumeError>> {
        Box::pin(async move {
            if self.is_up() {
                return Ok(());
            }
            self.dials.fetch_add(1, Ordering::SeqCst);
            let _ = self.wire.subscribe().wait_for(|wire| wire.reachable).await;
            self.wire.send_modify(|wire| {
                if !wire.up {
                    wire.up = true;
                    wire.generation += 1;
                }
            });
            Ok(())
        })
    }
    fn entry_kind<'a>(&'a self, path: &'a AppPath) -> Fut<'a, Result<EntryKind, VolumeError>> {
        Box::pin(async move {
            self.question(path).await?;
            self.inner.entry_kind(&self.led(path)).await
        })
    }
    fn get_metadata<'a>(&'a self, path: &'a AppPath) -> Fut<'a, Result<FileEntry, VolumeError>> {
        Box::pin(async move {
            self.question(path).await?;
            self.inner.get_metadata(&self.led(path)).await
        })
    }
    fn delete<'a>(&'a self, path: &'a AppPath) -> Fut<'a, Result<(), VolumeError>> {
        Box::pin(async move {
            if !self.is_up() {
                return Err(dropped());
            }
            let number = {
                let mut sent = self.sent.lock_ignore_poison();
                sent.push(path.wire().into_owned());
                sent.len() - 1
            };
            let others = self.on_its_way.fetch_add(1, Ordering::SeqCst);
            self.most_at_once.fetch_max(others + 1, Ordering::SeqCst);
            let act = {
                let mut hook = self.on_delete.lock_ignore_poison();
                match &*hook {
                    Some((wanted, _)) if *wanted == number => hook.take(),
                    _ => None,
                }
            };
            if let Some((_, act)) = act {
                act();
            }
            let answer = self.answer_delete(path, others > 0).await;
            self.on_its_way.fetch_sub(1, Ordering::SeqCst);
            answer
        })
    }
    fn delete_with_cancel<'a>(
        &'a self,
        path: &'a AppPath,
        _cancel: Option<&'a CancellationToken>,
    ) -> Fut<'a, Result<(), VolumeError>> {
        self.delete(path)
    }
    fn delete_directory<'a>(
        &'a self,
        path: &'a AppPath,
        _cancel: Option<&'a CancellationToken>,
    ) -> Fut<'a, Result<(), VolumeError>> {
        self.delete(path)
    }
});

/// One delete on [`Server`], journaled, that a cell can pause and cancel.
pub(super) struct Rig {
    pub(super) engine: TestOperations,
    log: TestOperationLog,
    pub(super) server: Arc<Server>,
    pub(super) state: Arc<WriteOperationState>,
}

/// What a delete came to.
pub(super) struct Run {
    pub(super) result: Result<(), WriteOperationError>,
    pub(super) sink: CollectorEventSink,
    /// The names of the files its history says it deleted, sorted.
    pub(super) history: Vec<String>,
    /// How many files it says went.
    pub(super) counted: usize,
}

impl Rig {
    pub(super) fn on(server: Server) -> Arc<Self> {
        let log = TestOperationLog::new("overlapping-deletes");
        let engine = TestOperations::journaling_into(&log);
        let state = engine
            .new_operation_state(Duration::ZERO)
            .with_outage_policy(OutagePolicy {
                budget: WAIT,
                cadence: CADENCE,
                poll_every: Duration::from_millis(5),
                attempt_timeout: WAIT,
            });
        Arc::new(Self {
            engine,
            log,
            server: Arc::new(server),
            state: Arc::new(state),
        })
    }

    pub(super) fn cancel(&self) {
        self.engine
            .cancel_write_operation(&OperationId::from_wire(OPERATION), false);
    }

    pub(super) fn pause(&self) {
        assert!(crate::testing::pause_write_operation(
            &self.engine,
            &OperationId::from_wire(OPERATION)
        ));
    }

    pub(super) fn resume(&self) {
        assert!(crate::testing::resume_write_operation(
            &self.engine,
            &OperationId::from_wire(OPERATION)
        ));
    }

    /// The files the history has by now, sorted.
    pub(super) fn history(&self) -> Vec<String> {
        let conn = open_read_connection(self.log.db()).expect("the log");
        let mut went: Vec<String> = read_operation_items(&conn, &OperationId::from_wire(OPERATION), 1_000)
            .expect("items")
            .into_iter()
            .filter(|item| item.entry_type == EntryType::File)
            .map(|item| item.source_name)
            .collect();
        went.sort();
        went
    }

    pub(super) async fn delete(&self, sources: &[&str]) -> Run {
        let id = OperationId::from_wire(OPERATION);
        let _registered = self.engine.register_state(OPERATION, Arc::clone(&self.state));
        journal::open_volume_op(
            self.state.scope(),
            &id,
            OpKind::Delete,
            Initiator::User,
            &test_volume_id(VOLUME),
            None,
            0,
        );
        let sources: Vec<AppPathBuf> = sources.iter().map(|path| at(path)).collect();
        let sink = CollectorEventSink::new();
        let result = delete_volume_files_with_progress_inner(
            Arc::clone(&self.server) as Arc<dyn Volume>,
            &test_volume_id(VOLUME),
            &sink,
            &id,
            &self.state,
            &sources,
            &WriteOperationConfig::default(),
        )
        .await;
        journal::finalize_op_recorded(
            self.state.scope(),
            OpKind::Delete,
            ExecutionStatus::Done,
            &self.state.endings,
        );
        Run {
            result,
            sink,
            history: self.history(),
            counted: self.state.endings.removed(),
        }
    }

    /// Starts deleting `sources` on a task of its own.
    pub(super) fn start(self: &Arc<Self>, sources: &[&str]) -> tokio::task::JoinHandle<Run> {
        let rig = Arc::clone(self);
        let sources: Vec<String> = sources.iter().map(|path| (*path).to_owned()).collect();
        tokio::spawn(async move {
            let sources: Vec<&str> = sources.iter().map(String::as_str).collect();
            rig.delete(&sources).await
        })
    }

    /// The delete says it waits for the server.
    pub(super) async fn waits_for_the_server(&self) {
        wait_until_async(WAIT, "the delete to wait for the server", || {
            self.state.outage.waiting_for().is_some()
        })
        .await;
    }
}

impl Run {
    pub(super) fn was_cancelled(&self) -> bool {
        let said = self.sink.cancelled.lock_ignore_poison().len();
        assert!(said <= 1, "said once");
        matches!(self.result, Err(WriteOperationError::Cancelled { .. })) && said == 1
    }
}

/// The last names of `paths`, sorted, as the history spells them.
pub(super) fn names<P: AsRef<str>>(paths: &[P]) -> Vec<String> {
    let mut names: Vec<String> = paths
        .iter()
        .map(|path| path.as_ref().rsplit('/').next().unwrap_or_default().to_owned())
        .collect();
    names.sort();
    names
}
