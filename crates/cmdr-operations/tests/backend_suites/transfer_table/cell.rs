//! One cell: open the drives, plant the tree, run the operation, read both sides back.
//!
//! What a pause, a cancel, a rollback, or an undo adds on the way, and what each owes afterwards, is in
//! `stopped.rs`; where the operation is held for it, in `door.rs`.

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use cmdr_fs::app_path::AppPathBuf;
use cmdr_fs::ignore_poison::IgnorePoison;
use cmdr_operation_log::store::{open_read_connection, read_typed_rollback_units};
use cmdr_operation_log::types::{Initiator, OperationId};
use cmdr_operations::testing::{CollectorEventSink, TestOperationLog, TrashCleanup, std_view};
use cmdr_operations::{
    OperationEventSink, Operations, VolumeCopyConfig, WriteOperationConfig, WriteOperationError,
    WriteOperationStartResult,
};

use super::super::network_transfer_test_support::{read_all, tree_fingerprint};
use super::super::suite_host::{engine_journaling_into, suite_engine};
use super::DriveType;
use super::door::Door;
use super::drives::Drive;
use super::stopped::{Sides, Stop, Undoing, after_a_stop, rollback_of};
use super::tree::{self, FROM, TO, Tree};

/// How long a whole cell gets, connecting included. The slowest, on the fake ADB phone, takes about seven
/// seconds in a debug build, so this is for the one that would never end. ❗ Under nextest's own limit for these cells
/// (`.config/nextest.toml`), which kills a test without a word about where it stood.
pub(super) const CELL_LIMIT: Duration = Duration::from_secs(20);

const ZIP: &str = "packed.zip";

/// An operation from one drive to another, or to another folder of the same drive.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum PairOp {
    Copy,
    Move,
    Compress,
}

/// What happens to an operation between two drives.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Run {
    /// Nothing: it runs to its end.
    Plain,
    /// It's paused in the middle of the big file, and goes on.
    Paused,
    /// It's canceled there, keeping what arrived.
    Canceled,
    /// It's rolled back there.
    RolledBack,
    /// It runs to its end, and is undone from the operation log afterwards.
    Undone,
}

impl Run {
    /// Whether a cell has to hold the operation at a place it knows.
    fn stops_on_the_way(self) -> bool {
        matches!(self, Self::Paused | Self::Canceled | Self::RolledBack)
    }

    /// Whether it ends the way a plain one does.
    fn ends_plain(self) -> bool {
        matches!(self, Self::Plain | Self::Paused)
    }
}

/// An operation on one drive.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum OneDriveOp {
    Delete,
    Trash,
}

/// Every operation of the table, for what a drive type can't do.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Op {
    Copy,
    Move,
    Compress,
    Delete,
    Trash,
}

impl Op {
    pub(super) const ALL: [Self; 5] = [Self::Copy, Self::Move, Self::Compress, Self::Delete, Self::Trash];
}

impl From<PairOp> for Op {
    fn from(op: PairOp) -> Self {
        match op {
            PairOp::Copy => Self::Copy,
            PairOp::Move => Self::Move,
            PairOp::Compress => Self::Compress,
        }
    }
}

impl From<OneDriveOp> for Op {
    fn from(op: OneDriveOp) -> Self {
        match op {
            OneDriveOp::Delete => Self::Delete,
            OneDriveOp::Trash => Self::Trash,
        }
    }
}

/// Where a cell stands, for the message when its time is up.
#[derive(Clone)]
pub(super) struct Progress(Arc<Mutex<&'static str>>);

impl Progress {
    pub(super) fn now(&self, doing: &'static str) {
        *self.0.lock_ignore_poison() = doing;
    }
}

/// The cell for `op` from a `from` drive to a `to` drive.
pub(super) fn run_pair(run: Run, op: PairOp, from: DriveType, to: DriveType) {
    let name = match run {
        Run::Plain => format!("{op:?} from {from:?} to {to:?}"),
        _ => format!("{run:?}: {op:?} from {from:?} to {to:?}"),
    };
    under_the_limit(name, move |progress| pair(run, op, from, to, progress));
}

/// The cell for `op` on one drive.
pub(super) fn run_on_one(op: OneDriveOp, on: DriveType) {
    under_the_limit(format!("{op:?} on {on:?}"), move |progress| one_drive(op, on, progress));
}

/// Runs a cell on a runtime of its own and fails it by name once [`CELL_LIMIT`] is over. The cell is
/// a task, so one that blocks its thread can't keep the clock from being read, and the runtime goes
/// without waiting for it.
#[track_caller]
fn under_the_limit<F: Future<Output = ()> + Send + 'static>(name: String, cell: impl FnOnce(Progress) -> F) {
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(4)
        .enable_all()
        .build()
        .expect("a runtime");
    let progress = Progress(Arc::new(Mutex::new("starting")));
    let running = runtime.spawn(cell(progress.clone()));
    let ended = runtime.block_on(async { tokio::time::timeout(CELL_LIMIT, running).await });
    runtime.shutdown_background();
    let doing = *progress.0.lock_ignore_poison();
    match ended {
        Ok(Ok(())) => {}
        Ok(Err(failed)) => panic!("{name} went wrong while {doing}: {}", what_it_said(failed)),
        Err(_) => panic!("{name} never ended: after {CELL_LIMIT:?} it was still {doing}"),
    }
}

fn what_it_said(failed: tokio::task::JoinError) -> String {
    let said = failed.into_panic();
    let text = said.downcast_ref::<String>().map(String::as_str);
    text.or_else(|| said.downcast_ref::<&str>().copied())
        .unwrap_or("a panic without a message")
        .to_owned()
}

async fn pair(run: Run, op: PairOp, from: DriveType, to: DriveType, progress: Progress) {
    if let Some(why) = from.cannot(op.into()).or_else(|| to.cannot(op.into())) {
        panic!("no pair is left out today, so nothing here can check that this still holds: {why}");
    }
    progress.now("connecting");
    let carried = if (from, to) == (DriveType::Local, DriveType::Local) {
        Tree::WITHIN_THE_DISK
    } else {
        Tree::USUAL
    };
    let door = run.stops_on_the_way().then(|| Door::new(op, carried));
    let source = from.open(door.as_ref()).await;
    // Within one type means within one drive: that's where a copy can wait for itself.
    let other = if from == to { None } else { Some(to.open(None).await) };
    let dest = other.as_ref().unwrap_or(&source);

    progress.now("writing the files to pick up");
    tree::plant(carried, &*source.volume, &source.folder.join(FROM)).await;
    make_folder(dest, TO).await;

    progress.now("running the operation");
    let undone = (run == Run::Undone).then(Undoing::new);
    let engine = undone.as_ref().map_or(suite_engine(), |undone| &undone.engine);
    // Files on this computer are read past any drive: by the local engine within it, and by a compress.
    let reads_the_disk_itself = from == DriveType::Local && (to == DriveType::Local || op == PairOp::Compress);
    let heard = door.as_ref().filter(|_| reads_the_disk_itself);
    let started = start(run, engine, op, &source, dest, heard).await;
    let stop = match (run, &door) {
        (Run::Paused, Some(door)) => {
            started.pause_and_go_on(engine, door, op, &progress).await;
            started.ends().await;
            None
        }
        (Run::Canceled | Run::RolledBack, Some(door)) => {
            let stop = Stop {
                op,
                roll_back: run == Run::RolledBack,
                support: rollback_of(op, from, to).0,
                lands_a_file_first: op != PairOp::Compress && !reads_the_disk_itself,
            };
            Some(started.stop_at(engine, door, stop, &progress).await)
        }
        _ => {
            started.ends().await;
            None
        }
    };
    if let Some(undone) = undone {
        progress.now("undoing it");
        undone.undo(&started).await;
    }

    progress.now("reading both sides back");
    let mut now = contents(&source).await;
    if let Some(dest) = &other {
        now.extend(contents(dest).await);
    }
    if run.ends_plain() {
        take_out_the_archive(op, carried, dest, &mut now).await;
    }
    let in_the_source = format!("{FROM}/");
    let (left, arrived): (Vec<_>, Vec<_>) = now.into_iter().partition(|line| line.starts_with(&in_the_source));
    match stop {
        Some(stop) => after_a_stop(&stop, op, carried, &Sides { left, arrived }),
        None => {
            let takes_the_originals = op == PairOp::Move && run.ends_plain();
            let expected = if takes_the_originals {
                tree::empty(FROM)
            } else {
                tree::whole(carried, FROM)
            };
            assert_eq!(left, expected, "the source's side after it");
            let lands_the_tree = op != PairOp::Compress && run.ends_plain();
            let expected = if lands_the_tree {
                tree::whole(carried, TO)
            } else {
                tree::empty(TO)
            };
            assert_eq!(arrived, expected, "the destination's side after it");
        }
    }
    source.assert_nothing_outside().await;
    dest.assert_nothing_outside().await;

    progress.now("cleaning up");
    if let Some(dest) = other {
        dest.leave().await;
    }
    source.leave().await;
}

async fn one_drive(op: OneDriveOp, on: DriveType, progress: Progress) {
    progress.now("connecting");
    let drive = on.open(None).await;
    if let Some(why) = on.cannot(op.into()) {
        // Trash is the only thing any type can't do, and a drive says so itself.
        assert!(
            !drive.volume.has_trash(),
            "it has a trash now, so this no longer holds: {why}"
        );
        drive.leave().await;
        return;
    }

    progress.now("writing the files to pick up");
    tree::plant(Tree::USUAL, &*drive.volume, &drive.folder.join(FROM)).await;

    progress.now("running the operation");
    match op {
        OneDriveOp::Delete => {
            let events = Arc::new(CollectorEventSink::new());
            let began = suite_engine()
                .delete_files_start(
                    Arc::clone(&events) as Arc<dyn OperationEventSink>,
                    picked(&drive),
                    WriteOperationConfig::default(),
                    Some(drive.id.clone()),
                    Initiator::User,
                    None,
                )
                .await;
            Started::new(events, began).ends().await;
        }
        OneDriveOp::Trash => trash_and_find(&drive).await,
    }

    progress.now("reading the drive back");
    assert_eq!(contents(&drive).await, tree::empty(FROM), "the drive after it");
    drive.assert_nothing_outside().await;

    progress.now("cleaning up");
    drive.leave().await;
}

/// One operation the engine took, and what it says.
pub(super) struct Started {
    pub(super) events: Arc<CollectorEventSink>,
    pub(super) id: OperationId,
}

impl Started {
    #[track_caller]
    fn new(events: Arc<CollectorEventSink>, began: Result<WriteOperationStartResult, WriteOperationError>) -> Self {
        let began = began.unwrap_or_else(|refusal| panic!("the engine wouldn't start it: {refusal:?}"));
        let id = OperationId::from_wire(began.operation_id.as_str());
        Self { events, id }
    }

    /// Whether it's over, however it went.
    pub(super) fn is_over(&self) -> bool {
        !self.events.settled.lock_ignore_poison().is_empty()
    }

    /// Waits until it's over, with nothing asked and nothing refused on the way.
    pub(super) async fn is_over_cleanly(&self) {
        // The cell's own limit started earlier, so it's the one that speaks.
        cmdr_fs::testing::wait_until_async(CELL_LIMIT, "the operation to settle", || {
            !self.events.conflicts.lock_ignore_poison().is_empty() || self.is_over()
        })
        .await;
        let conflicts = self.events.conflicts.lock_ignore_poison();
        assert!(
            conflicts.is_empty(),
            "it asked about a clash in an empty folder: {conflicts:?}"
        );
        let errors = self.events.errors.lock_ignore_poison();
        assert!(errors.is_empty(), "it stopped: {errors:?}");
    }

    /// Waits for its end, which has to be a clean one with everything done.
    async fn ends(&self) {
        self.is_over_cleanly().await;
        assert_eq!(
            self.events.complete.lock_ignore_poison().len(),
            1,
            "it says once that it's done"
        );
    }
}

/// Starts `op` the way the app does: by the drives' ids. With a `door`, what the engine tells its
/// listener is where the operation is held.
async fn start(
    run: Run,
    engine: &Operations,
    op: PairOp,
    source: &Drive,
    dest: &Drive,
    door: Option<&Door>,
) -> Started {
    let events = Arc::new(CollectorEventSink::new());
    let sink = match door {
        Some(door) => door.before_the_listener(Arc::clone(&events)),
        None => Arc::clone(&events) as Arc<dyn OperationEventSink>,
    };
    let (from, items, to) = (source.id.clone(), picked(source), dest.id.clone());
    let place = |path: PathBuf| dest.place(&path).wire().into_owned();
    let folder = place(dest.folder.join(TO));
    let config = VolumeCopyConfig {
        // Every part of a file is told: to a listener that holds it there, and to a stop that asks what
        // had landed before it.
        progress_interval_ms: if run.stops_on_the_way() {
            0
        } else {
            VolumeCopyConfig::default().progress_interval_ms
        },
        ..VolumeCopyConfig::default()
    };
    let user = Initiator::User;
    let began = match op {
        PairOp::Copy => {
            let copy = engine.start_volume_copy(sink, from, items, to, folder, config, user, None);
            copy.await
        }
        PairOp::Move => {
            let moved = engine.start_volume_move(sink, from, items, to, folder, config, user, None);
            moved.await
        }
        PairOp::Compress => {
            let zip = place(dest.folder.join(TO).join(ZIP));
            let packed = engine.start_volume_compress(sink, from, items, to, zip, config, None, user);
            packed.await
        }
    };
    Started::new(events, began)
}

fn picked(drive: &Drive) -> Vec<AppPathBuf> {
    let from = drive.folder.join(FROM);
    tree::PICKED.iter().map(|name| drive.place(&from.join(name))).collect()
}

async fn make_folder(drive: &Drive, name: &str) {
    let folder = drive.place(&drive.folder.join(name));
    let made = drive.volume.create_directory_all(&folder).await;
    made.unwrap_or_else(|e| panic!("making the {name} folder: {e:?}"));
}

/// Everything in the cell's folder, so a leftover of ours anywhere in it is a line too many.
async fn contents(drive: &Drive) -> Vec<String> {
    tree_fingerprint(&*drive.volume, &drive.folder).await
}

/// Checks what a compress packed and takes the archive's own line out of `lines`: its bytes differ
/// from run to run.
async fn take_out_the_archive(op: PairOp, carried: Tree, dest: &Drive, lines: &mut Vec<String>) {
    if op != PairOp::Compress {
        return;
    }
    let its_line = format!("{TO}/{ZIP}\t");
    lines.retain(|line| !line.starts_with(&its_line));
    let bytes = read_all(&*dest.volume, &dest.folder.join(TO).join(ZIP)).await;
    assert_eq!(tree::in_zip(bytes), tree::whole(carried, ""), "what the archive holds");
}

/// Trashes the tree and reads it back where the engine's own journal says it landed.
async fn trash_and_find(drive: &Drive) {
    let sources = picked(drive);
    let natives: Vec<PathBuf> = sources.iter().map(|source| std_view(source)).collect();
    // The real Trash, so it's emptied of this cell's items however the cell ends.
    let _macos = TrashCleanup::of(&natives);
    let log = TestOperationLog::new("transfer-table-trash");
    let engine: Operations = engine_journaling_into(&log);
    let events = Arc::new(CollectorEventSink::new());
    let began = engine
        .trash_files_start(
            Arc::clone(&events) as Arc<dyn OperationEventSink>,
            sources,
            None,
            WriteOperationConfig::default(),
            Initiator::User,
            None,
        )
        .await;
    let operation = began
        .as_ref()
        .map(|began| OperationId::from_wire(began.operation_id.as_str()));
    let operation = operation.ok();
    Started::new(events, began).ends().await;

    log.writer().flush_blocking().expect("the journal is written");
    let db = open_read_connection(log.db()).expect("the journal opens");
    let operation = operation.expect("a started operation has an id");
    let rows = read_typed_rollback_units(&db, &operation, i64::MAX, 100).expect("the journal reads");
    let landed: Vec<PathBuf> = rows
        .iter()
        .filter_map(|row| row.dest_path.as_deref().map(std_view))
        .collect();
    let _linux = InTheLinuxTrash(landed.clone());
    // A name taken in the Trash gets another there, so an item is known by the row it left from.
    let where_is = |name: &str| {
        let (item, inside) = name
            .split_once('/')
            .map_or((name, None), |(item, inside)| (item, Some(inside)));
        let row = rows.iter().find(|row| std_view(&row.source_path).ends_with(item));
        let at = row.and_then(|row| row.dest_path.as_deref()).map(std_view);
        let at = at.unwrap_or_else(|| panic!("the journal says where {item} landed: {rows:?}"));
        inside.map_or_else(|| at.clone(), |inside| at.join(inside))
    };
    tree::assert_on_disk(Tree::USUAL, where_is);
}

/// Takes what a cell trashed out of Linux's trash again, with the record beside each item.
/// [`TrashCleanup`] does it on macOS.
struct InTheLinuxTrash(Vec<PathBuf>);

impl Drop for InTheLinuxTrash {
    fn drop(&mut self) {
        if !cfg!(target_os = "linux") {
            return;
        }
        for item in &self.0 {
            let _ = std::fs::remove_dir_all(item).or_else(|_| std::fs::remove_file(item));
            if let (Some(name), Some(trash)) = (item.file_name(), item.parent().and_then(Path::parent)) {
                let record = format!("{}.trashinfo", name.to_string_lossy());
                let _ = std::fs::remove_file(trash.join("info").join(record));
            }
        }
    }
}
