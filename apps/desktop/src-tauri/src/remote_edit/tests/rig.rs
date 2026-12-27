//! A server in memory, a clock that moves when told, a Trash that's a folder, an editor that saves the
//! ways real ones do, and the real queue, store, and write engine between them.

use std::collections::HashMap;
use std::io;
use std::path::{Path, PathBuf};
use std::pin::Pin;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Condvar, Mutex, OnceLock};
use std::time::Duration;

use cmdr_archive::{ArchiveFormat, ArchiveVolume};
use cmdr_fs::app_path;
use cmdr_fs::app_path::{AppPath, PathArithmetic as _};
use cmdr_fs::ignore_poison::IgnorePoison;
use cmdr_fs::testing::{holds_within, test_volume_id};
use cmdr_fs::volume::host::VolumeHost;
use cmdr_fs::volume::host::same_place::PlaceLook;
use cmdr_fs::volume::{InMemoryVolume, ResolvedVolume, RoutedKind, Volume, VolumeId};
use cmdr_operation_log::types::OperationId;
use cmdr_operations::host::KeptOriginals;
use cmdr_operations::testing::{TestOperationLog, TestOperations};
use cmdr_operations::{Operations, SaveLanded};
use cmdr_remote_edit::{LogEntryId, Millis, Originals, SessionId, SessionStore};
use futures_util::future::{BoxFuture, FutureExt as _};
use tokio::sync::oneshot;

use super::super::host::{Host, WipeHeld};
use super::super::outside::{Held, News, Outside};
use super::super::put_back::PutBacks;
use super::super::sessions::OpenRequest;
use super::super::starting;
use super::super::wire::{RemoteEdit, RemoteEditNotOpened, RemoteEditOpenOutcome, RemoteEditStatus};
use crate::settings::RemoteEditSettings;
use crate::test_support::{TestDir, wait_until_async};

pub(super) const ORIGINAL: &[u8] = b"listen 80;\n";
const WAIT: Duration = Duration::from_secs(6);

pub(super) fn file() -> &'static AppPath {
    app_path!("/etc/site.conf")
}

pub(super) fn server_id() -> VolumeId {
    test_volume_id("remote-edit-server")
}

#[derive(Default)]
struct Clock {
    now: Mutex<u64>,
    sleepers: Mutex<Vec<(u64, oneshot::Sender<()>)>>,
}

impl Clock {
    /// ❗ Under the sleepers' lock, like [`Self::lie_down`]: one that worked out its time just before this and lay
    /// down after it would never be woken.
    fn advance(&self, time: Duration) {
        let mut sleepers = self.sleepers.lock_ignore_poison();
        let now = {
            let mut now = self.now.lock_ignore_poison();
            *now += u64::try_from(time.as_millis()).expect("a short time");
            *now
        };
        let (due, later) = std::mem::take(&mut *sleepers)
            .into_iter()
            .partition(|(at, _)| *at <= now);
        *sleepers = later;
        for (_, wake) in due {
            let _ = wake.send(()); // a timer nobody waits for any more
        }
    }

    fn lie_down(&self, time: Duration) -> oneshot::Receiver<()> {
        let (wake, woken) = oneshot::channel();
        let mut sleepers = self.sleepers.lock_ignore_poison();
        let due = *self.now.lock_ignore_poison() + u64::try_from(time.as_millis()).expect("a short time");
        sleepers.push((due, wake));
        woken
    }

    /// Whether anyone sleeps for exactly `time` from now.
    fn has_sleeper(&self, time: Duration) -> bool {
        let sleepers = self.sleepers.lock_ignore_poison();
        let at = *self.now.lock_ignore_poison() + u64::try_from(time.as_millis()).expect("a short time");
        sleepers.iter().any(|(due, wake)| *due == at && !wake.is_closed())
    }

    /// Whether anyone's sleep ends within `time`. A session that sets its timer while the clock moves
    /// sleeps for less than it asked, and so does one that has settled for long.
    fn has_sleeper_within(&self, time: Duration) -> bool {
        let at = *self.now.lock_ignore_poison() + u64::try_from(time.as_millis()).expect("a short time");
        let sleepers = self.sleepers.lock_ignore_poison();
        sleepers.iter().any(|(due, wake)| *due <= at && !wake.is_closed())
    }
}

/// Lets the owner put files in `folder`, or nobody.
#[cfg(unix)]
pub(super) fn allow_writing(folder: &Path, is_allowed: bool) {
    use std::os::unix::fs::PermissionsExt as _;

    let mode = if is_allowed { 0o700 } else { 0o500 };
    std::fs::set_permissions(folder, std::fs::Permissions::from_mode(mode)).expect("permissions");
}

type Touch = Arc<dyn Fn() + Send + Sync>;

pub(super) struct World {
    engine: OnceLock<Arc<TestOperations>>,
    server: Arc<InMemoryVolume>,
    is_online: AtomicBool,
    clock: Clock,
    settings: Mutex<RemoteEditSettings>,
    watches: Mutex<HashMap<PathBuf, Touch>>,
    trash: PathBuf,
    trashed: AtomicUsize,
    marked: Mutex<Vec<PathBuf>>,
    pub(super) news: Mutex<Vec<News>>,
    is_awake: Arc<AtomicBool>,
    /// The disk takes nothing more in a session's folder once its copy is there to watch.
    #[cfg(unix)]
    pub(super) is_disk_full: AtomicBool,
    /// Whoever steps a session now is stuck there, like on a disk that doesn't answer.
    is_stalled: Mutex<bool>,
    moves_again: Condvar,
    /// Once something is in this folder, a minute has gone by: for a read that takes that long.
    pub(super) slow_until_in: Mutex<Option<PathBuf>>,
    /// The zips on the server, each as its own volume.
    zips: Mutex<Vec<Arc<ArchiveVolume>>>,
}

struct Awake(Arc<AtomicBool>);

impl Drop for Awake {
    fn drop(&mut self) {
        self.0.store(false, Ordering::SeqCst);
    }
}

impl Outside for World {
    fn operations(&self) -> Option<Operations> {
        self.engine.get().map(|engine| Operations::clone(engine))
    }

    fn volume(&self, id: &VolumeId) -> Option<Arc<dyn Volume>> {
        let is_there = *id == server_id() && self.is_online.load(Ordering::SeqCst);
        is_there.then(|| Arc::clone(&self.server) as Arc<dyn Volume>)
    }

    fn resolve<'a>(&'a self, id: &'a VolumeId, path: &'a AppPath) -> BoxFuture<'a, ResolvedVolume> {
        let zips = self.zips.lock_ignore_poison();
        let zip = zips
            .iter()
            .find(|zip| path.starts_with(zip.root()) && *path != *zip.root());
        let resolved = match zip {
            Some(zip) => ResolvedVolume {
                volume: Some(Arc::clone(zip) as Arc<dyn Volume>),
                path: path.to_owned(),
                routed: Some(RoutedKind::Archive),
                unconfirmed: None,
            },
            None => ResolvedVolume::passthrough_at(self.volume(id), path),
        };
        std::future::ready(resolved).boxed()
    }

    fn now(&self) -> Millis {
        let mut is_stalled = self.is_stalled.lock_ignore_poison();
        while *is_stalled {
            is_stalled = self.moves_again.wait(is_stalled).expect("nobody panics with it");
        }
        drop(is_stalled);
        let mut slow = self.slow_until_in.lock_ignore_poison();
        let is_there =
            |folder: &PathBuf| cmdr_fs::dir_read::read_dir(folder).is_ok_and(|mut held| held.next().is_some());
        if slow.take_if(|folder| is_there(folder)).is_some() {
            self.clock.advance(Duration::from_secs(60));
        }
        drop(slow);
        Millis(*self.clock.now.lock_ignore_poison())
    }

    fn after(&self, time: Duration) -> BoxFuture<'static, ()> {
        let woken = self.clock.lie_down(time);
        async move {
            if woken.await.is_err() {
                std::future::pending::<()>().await;
            }
        }
        .boxed()
    }

    fn settings(&self) -> RemoteEditSettings {
        *self.settings.lock_ignore_poison()
    }

    fn watch(&self, folder: &Path, on_touch: Box<dyn Fn() + Send + Sync>) -> Option<Held> {
        assert!(folder.is_dir(), "the folder is there to watch");
        #[cfg(unix)]
        if self.is_disk_full.load(Ordering::SeqCst) {
            allow_writing(folder.parent().expect("a session's folder"), false);
        }
        self.watches
            .lock_ignore_poison()
            .insert(folder.to_path_buf(), Arc::from(on_touch));
        Some(Box::new(()))
    }

    fn trash(&self, path: &Path) -> io::Result<()> {
        let n = self.trashed.fetch_add(1, Ordering::SeqCst);
        std::fs::rename(path, self.trash.join(n.to_string()))
    }

    fn mark_downloaded(&self, file: &Path) {
        assert!(file.is_file(), "there's something to mark");
        self.marked.lock_ignore_poison().push(file.to_path_buf());
    }

    fn stay_awake(&self) -> Option<Held> {
        self.is_awake.store(true, Ordering::SeqCst);
        Some(Box::new(Awake(Arc::clone(&self.is_awake))))
    }

    fn tell(&self, news: News) {
        self.news.lock_ignore_poison().push(news);
    }
}

struct Kept {
    originals: Originals,
    host: Mutex<Option<Arc<Host>>>,
}

impl KeptOriginals for Kept {
    fn original_of<'a>(&'a self, op_id: &'a OperationId) -> Pin<Box<dyn Future<Output = Option<PathBuf>> + Send + 'a>> {
        Box::pin(async move {
            self.originals
                .find(&LogEntryId::try_from(op_id.as_str().to_owned()).ok()?)
        })
    }

    fn place_of(&self, op_id: &OperationId) -> Option<PlaceLook> {
        self.host.lock_ignore_poison().as_ref()?.place_of_edit(op_id)
    }

    fn went_back(&self, op_id: &OperationId, volume: &VolumeId, landed: &SaveLanded) {
        if let Some(host) = &*self.host.lock_ignore_poison() {
            host.original_went_back(op_id, volume, landed);
        }
    }
}

pub(super) struct Rig {
    pub(super) world: Arc<World>,
    pub(super) host: Arc<Host>,
    pub(super) put_backs: PutBacks,
    pub(super) log: TestOperationLog,
    kept: Arc<Kept>,
    pub(super) dir: TestDir,
}

/// What an app was handed, once it was.
pub(super) type Handed = Arc<Mutex<Vec<PathBuf>>>;

/// The sessions go on without the test, and would write their records into a folder that's being removed, or
/// make it anew. ❌ No panic in here: a failing test is unwinding already.
impl Drop for Rig {
    fn drop(&mut self) {
        self.stall(false);
        self.host.close();
        *self.kept.host.lock_ignore_poison() = None;
        // ❗ An empty list of sessions isn't enough: one leaves it before its last effects, which hold the host.
        // Only this and the task that opens files again (`starting::new_host`) hold it for good.
        holds_within(WAIT, || Arc::strong_count(&self.host) <= 2);
    }
}

impl Rig {
    pub(super) async fn new() -> Self {
        Self::on(InMemoryVolume::new("testnas")).await
    }

    pub(super) async fn on(server: InMemoryVolume) -> Self {
        let dir = TestDir::new("remote-edit-host");
        std::fs::create_dir(dir.join("trash")).expect("a Trash");
        server.create_directory(app_path!("/etc")).await.expect("a folder");
        server.create_file(file(), ORIGINAL).await.expect("a file");
        let server = Arc::new(server);
        let log = TestOperationLog::opened("remote-edit-host");
        let originals = Originals::new(dir.join("originals"));
        let kept = Arc::new(Kept {
            originals,
            host: Mutex::default(),
        });
        let engine = TestOperations::with(|b| b.operation_log(log.log().clone()).kept_originals(kept.clone()));
        engine
            .volumes()
            .register(&server_id(), Arc::clone(&server) as Arc<dyn Volume>);
        let world = Arc::new(World {
            engine: OnceLock::from(Arc::new(engine)),
            server,
            is_online: AtomicBool::new(true),
            clock: Clock::default(),
            settings: Mutex::default(),
            watches: Mutex::default(),
            trash: dir.join("trash"),
            trashed: AtomicUsize::new(0),
            marked: Mutex::default(),
            news: Mutex::default(),
            is_awake: Arc::default(),
            #[cfg(unix)]
            is_disk_full: AtomicBool::new(false),
            is_stalled: Mutex::default(),
            moves_again: Condvar::new(),
            slow_until_in: Mutex::default(),
            zips: Mutex::default(),
        });
        world.clock.advance(Duration::from_secs(1_000_000));
        let host = launched(&world, &dir, &kept).await;
        Self {
            world,
            host,
            put_backs: PutBacks::default(),
            log,
            kept,
            dir,
        }
    }

    /// The app dies where it stands, and starts again on what's on disk.
    pub(super) async fn relaunch(&mut self) {
        self.close_all().await;
        self.host = launched(&self.world, &self.dir, &self.kept).await;
    }

    async fn close_all(&self) {
        self.host.close();
        self.world.watches.lock_ignore_poison().clear();
        let host = Arc::clone(&self.host);
        wait_until_async(WAIT, "every session stops", || {
            host.sessions.lock_ignore_poison().live.is_empty()
        })
        .await;
    }

    pub(super) async fn until(&self, what: &str, is_so: impl Fn(&Self) -> bool) {
        wait_until_async(WAIT, what, || is_so(self)).await;
    }

    // ── Opening ──

    /// Asks for the file, and answers what the app will get.
    pub(super) async fn ask(&self, listed: bool) -> Handed {
        self.ask_for(file(), listed).await
    }

    pub(super) async fn ask_for(&self, path: &AppPath, listed: bool) -> Handed {
        let handed = Handed::default();
        let to = Arc::clone(&handed);
        let request = OpenRequest {
            volume_id: server_id(),
            path: path.to_owned(),
            listed,
            launch: Box::new(move |copy| {
                Box::pin(async move {
                    to.lock_ignore_poison().push(copy);
                    RemoteEditOpenOutcome::Opened
                })
            }),
        };
        starting::open(&self.host, request).await;
        handed
    }

    /// Opens the file, and answers where the app found it.
    pub(super) async fn open(&self, listed: bool) -> PathBuf {
        self.open_at(file(), listed).await
    }

    pub(super) async fn open_at(&self, path: &AppPath, listed: bool) -> PathBuf {
        let handed = self.ask_for(path, listed).await;
        self.until("the app gets the file", |_| !handed.lock_ignore_poison().is_empty())
            .await;

        handed.lock_ignore_poison()[0].clone()
    }

    pub(super) fn why_not_opened(&self) -> Option<RemoteEditNotOpened> {
        self.world.news.lock_ignore_poison().iter().find_map(|news| match news {
            News::OpenEnded(ended) => match &ended.outcome {
                RemoteEditOpenOutcome::NotOpened { why } => Some(why.clone()),
                _ => None,
            },
            _ => None,
        })
    }

    /// Puts a zip of `bytes` on the server at `at`.
    pub(super) async fn put_zip(&self, at: &AppPath, bytes: &[u8]) {
        self.server().create_file(at, bytes).await.expect("a zip");
        let host = VolumeHost::builder().runtime(tokio::runtime::Handle::current()).build();
        let server = Arc::clone(&self.world.server) as Arc<dyn Volume>;
        let zip = Arc::new(ArchiveVolume::new_at(server, at.to_owned(), ArchiveFormat::Zip, host));
        let volumes = self.engine().volumes();
        volumes.route(at, RoutedKind::Archive, Arc::clone(&zip) as Arc<dyn Volume>);
        self.world.zips.lock_ignore_poison().push(zip);
    }

    // ── The editor ──

    pub(super) fn touch(&self, copy: &Path) {
        let folder = copy.parent().expect("a folder");
        let touch = self.world.watches.lock_ignore_poison().get(folder).cloned();
        touch.expect("the folder is watched")();
    }

    pub(super) fn save(&self, copy: &Path, content: &[u8]) {
        std::fs::write(copy, content).expect("saved");
        self.touch(copy);
    }

    /// A save, and the quiet second after it.
    pub(super) async fn save_and_wait(&self, copy: &Path, content: &[u8]) {
        self.save(copy, content);
        self.quiet_second().await;
    }

    pub(super) async fn quiet_second(&self) {
        let second = Duration::from_secs(1);
        self.until("the quiet period starts", |rig| rig.world.clock.has_sleeper(second))
            .await;
        self.world.clock.advance(second);
    }

    /// Lets every quiet second pass until `content` is on the server: for saves that come one on top of
    /// another, whose timers replace each other.
    pub(super) async fn quiet_until_on_server(&self, content: &[u8]) {
        let second = Duration::from_secs(1);
        wait_until_async(WAIT, "the last save reaches the server", || {
            if self.world.clock.has_sleeper_within(second) {
                self.world.clock.advance(second);
            }
            let held = self.on_server(file()).now_or_never().flatten();
            held.as_deref() == Some(content)
        })
        .await;
    }

    /// Every session's next step takes until this is taken back.
    pub(super) fn stall(&self, is_stalled: bool) {
        *self.world.is_stalled.lock_ignore_poison() = is_stalled;
        self.world.moves_again.notify_all();
    }

    /// "Delete all Cmdr data", up to where the folder would go.
    pub(super) async fn let_go_for_wipe(&self) -> Result<(), WipeHeld> {
        self.let_go_within(WAIT).await
    }

    pub(super) async fn let_go_within(&self, patience: Duration) -> Result<(), WipeHeld> {
        let host = Arc::clone(&self.host);
        tokio::task::spawn_blocking(move || host.let_go_for_wipe(patience))
            .await
            .expect("it answers")
    }

    /// The app starts again, and hasn't looked at the kept copies yet: [`starting::launch`] does.
    pub(super) async fn restart_without_looking(&mut self) {
        self.close_all().await;
        let store = SessionStore::new(self.dir.join("sessions")).expect("a store");
        self.host = starting::new_host(
            Arc::clone(&self.world) as Arc<dyn Outside>,
            store,
            Originals::new(self.dir.join("originals")),
        );
    }

    /// Some copy was touched, and nobody has read since what it holds.
    pub(super) fn is_touched(&self) -> bool {
        let sessions = self.host.sessions.lock_ignore_poison();
        sessions
            .live
            .values()
            .any(|live| live.session.may_have_unsent() && !live.session.has_unsent())
    }

    /// Every copy was read since it was last touched, and its server has it.
    pub(super) fn is_all_read_and_sent(&self) -> bool {
        let sessions = self.host.sessions.lock_ignore_poison();
        sessions.live.values().all(|live| !live.session.may_have_unsent())
    }

    /// Everything the sessions were told so far is taken in.
    pub(super) async fn all_heard(&self) {
        let host = Arc::clone(&self.host);
        tokio::task::spawn_blocking(move || host.settings_heard())
            .await
            .expect("they answer");
    }

    /// How many files the quit question would name.
    pub(super) async fn unsent(&self) -> usize {
        let host = Arc::clone(&self.host);
        let unsent = tokio::task::spawn_blocking(move || host.unsent());
        unsent.await.expect("it answers").len()
    }

    /// Moves the clock to a second before `copy` was written.
    pub(super) fn go_to_just_before(&self, copy: &Path) {
        let written = cmdr_fs::disk::metadata(copy).and_then(|metadata| metadata.modified());
        let written = written.expect("a date").duration_since(std::time::UNIX_EPOCH);
        let ahead = written.expect("after 1970") - Duration::from_millis(self.world.now().0);
        self.advance(ahead - Duration::from_secs(1));
    }

    /// Moves the clock to a minute past the disk's.
    pub(super) fn catch_up_with_the_disk(&self) {
        let disk = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .expect("after 1970");
        let behind = disk.saturating_sub(Duration::from_millis(self.world.now().0));
        self.advance(behind + Duration::from_secs(60));
    }

    pub(super) fn advance(&self, time: Duration) {
        self.world.clock.advance(time);
    }

    // ── The server ──

    pub(super) async fn on_server(&self, path: &AppPath) -> Option<Vec<u8>> {
        let mut stream = self.world.server.open_read_stream(path).await.ok()?;
        let mut bytes = Vec::new();
        while let Some(chunk) = stream.next_chunk().await {
            bytes.extend(chunk.expect("a chunk"));
        }
        Some(bytes)
    }

    pub(super) async fn until_on_server(&self, content: &[u8]) {
        wait_until_async(WAIT, "the save reaches the server", || {
            // In memory and with nothing slowed down, so it's there at once.
            let held = self.on_server(file()).now_or_never().flatten();
            held.as_deref() == Some(content)
        })
        .await;
    }

    pub(super) fn server(&self) -> &InMemoryVolume {
        &self.world.server
    }

    pub(super) fn somebody_saves(&self, content: &[u8]) {
        self.world.server.replace_file_from_outside(file(), content.to_vec(), 7);
    }

    pub(super) fn go_offline(&self) {
        self.world.is_online.store(false, Ordering::SeqCst);
        self.engine().volumes().unregister(&server_id());
    }

    pub(super) fn come_back(&self) {
        self.engine()
            .volumes()
            .register(&server_id(), Arc::clone(&self.world.server) as Arc<dyn Volume>);
        self.world.is_online.store(true, Ordering::SeqCst);
        self.host.server_arrived(&server_id());
    }

    pub(super) fn engine(&self) -> &TestOperations {
        self.world.engine.get().expect("an engine")
    }

    // ── What everyone sees ──

    pub(super) fn row(&self) -> Option<RemoteEdit> {
        self.host.list().sessions.into_iter().next()
    }

    pub(super) fn status(&self) -> Option<RemoteEditStatus> {
        self.row().map(|row| row.status)
    }

    pub(super) fn status_of(&self, file: &AppPath) -> Option<RemoteEditStatus> {
        let rows = self.host.list().sessions;
        let row = rows.into_iter().find(|row| *row.path == *file.wire());
        row.map(|row| row.status)
    }

    /// The next time a waiting session asks for its server comes.
    pub(super) async fn next_ask(&self) {
        let asks_within = Duration::from_secs(30);
        self.until("somebody is about to ask", |rig| {
            rig.world.clock.has_sleeper_within(asks_within)
        })
        .await;
        self.world.clock.advance(asks_within);
    }

    pub(super) fn session_id(&self) -> SessionId {
        let sessions = self.host.sessions.lock_ignore_poison();
        sessions.live.values().next().expect("a session").id.clone()
    }

    pub(super) fn trashed(&self) -> Vec<Vec<u8>> {
        let entries = cmdr_fs::dir_read::read_dir(&self.world.trash).expect("a Trash");
        entries
            .map(|entry| std::fs::read(entry.expect("an entry").path()).expect("reads"))
            .collect()
    }

    pub(super) fn marked(&self) -> usize {
        self.world.marked.lock_ignore_poison().len()
    }

    pub(super) fn is_awake(&self) -> bool {
        self.world.is_awake.load(Ordering::SeqCst)
    }

    pub(super) fn set(&self, change: impl FnOnce(&mut RemoteEditSettings)) {
        change(&mut self.world.settings.lock_ignore_poison());
        self.host.settings_changed();
    }

    pub(super) fn session_folders(&self) -> usize {
        cmdr_fs::dir_read::read_dir(self.dir.join("sessions"))
            .expect("sessions")
            .count()
    }
}

async fn launched(world: &Arc<World>, dir: &TestDir, kept: &Arc<Kept>) -> Arc<Host> {
    let store = SessionStore::new(dir.join("sessions")).expect("a store");
    let host = starting::new_host(
        Arc::clone(world) as Arc<dyn Outside>,
        store,
        Originals::new(dir.join("originals")),
    );
    *kept.host.lock_ignore_poison() = Some(Arc::clone(&host));
    let launching = Arc::clone(&host);
    tokio::task::spawn_blocking(move || starting::launch(&launching))
        .await
        .expect("it launches");
    host
}
