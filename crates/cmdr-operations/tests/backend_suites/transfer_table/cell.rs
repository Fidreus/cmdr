//! One cell: open the drives, plant the tree, run the operation to its end, read both sides back.
//!
//! Every cell runs plain for now. A paused, canceled, or rolled back one differs in two places, and
//! only there: [`Started::ends`] (what happens between the start and the end) and the expectations
//! that follow it in [`pair`] and [`one_drive`].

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
use super::drives::Drive;
use super::tree;

/// How long a whole cell gets, connecting included. The slowest takes about two seconds, so this is
/// for the one that would never end. ❗ Under nextest's own limit for these cells
/// (`.config/nextest.toml`), which kills a test without a word about where it stood.
const CELL_LIMIT: Duration = Duration::from_secs(20);

/// The folder a cell takes its items from, and the one it puts them in.
const FROM: &str = "from";
const TO: &str = "to";
const ZIP: &str = "packed.zip";

/// An operation from one drive to another, or to another folder of the same drive.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum PairOp {
    Copy,
    Move,
    Compress,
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
struct Progress(Arc<Mutex<&'static str>>);

impl Progress {
    fn now(&self, doing: &'static str) {
        *self.0.lock_ignore_poison() = doing;
    }
}

/// The cell for `op` from a `from` drive to a `to` drive.
pub(super) fn run_pair(op: PairOp, from: DriveType, to: DriveType) {
    under_the_limit(format!("{op:?} from {from:?} to {to:?}"), move |progress| {
        pair(op, from, to, progress)
    });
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

async fn pair(op: PairOp, from: DriveType, to: DriveType, progress: Progress) {
    if let Some(why) = from.cannot(op.into()).or_else(|| to.cannot(op.into())) {
        panic!("no pair is left out today, so nothing here can check that this still holds: {why}");
    }
    progress.now("connecting");
    let source = from.open().await;
    // Within one type means within one drive: that's where a copy can wait for itself.
    let other = if from == to { None } else { Some(to.open().await) };
    let dest = other.as_ref().unwrap_or(&source);

    progress.now("writing the files to pick up");
    tree::plant(&*source.volume, &source.folder.join(FROM)).await;
    make_folder(dest, TO).await;

    progress.now("running the operation");
    let started = start(op, &source, dest).await;
    started.ends().await;
    let left = match op {
        PairOp::Copy | PairOp::Compress => tree::whole(FROM),
        PairOp::Move => tree::empty(FROM),
    };
    let arrived = match op {
        PairOp::Copy | PairOp::Move => tree::whole(TO),
        PairOp::Compress => tree::empty(TO),
    };

    progress.now("reading both sides back");
    let mut now = contents(&source).await;
    if let Some(dest) = &other {
        assert_eq!(now, left, "the source's side after it");
        now = contents(dest).await;
        take_out_the_archive(op, dest, &mut now).await;
        assert_eq!(now, arrived, "the destination's side after it");
    } else {
        take_out_the_archive(op, &source, &mut now).await;
        let mut both = [left, arrived].concat();
        both.sort();
        assert_eq!(now, both, "both folders after it");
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
    let drive = on.open().await;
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
    tree::plant(&*drive.volume, &drive.folder.join(FROM)).await;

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
struct Started {
    events: Arc<CollectorEventSink>,
}

impl Started {
    #[track_caller]
    fn new(events: Arc<CollectorEventSink>, began: Result<WriteOperationStartResult, WriteOperationError>) -> Self {
        began.unwrap_or_else(|refusal| panic!("the engine wouldn't start it: {refusal:?}"));
        Self { events }
    }

    /// Waits for its end, which has to be a clean one with nothing asked on the way.
    async fn ends(&self) {
        // The cell's own limit started earlier, so it's the one that speaks.
        cmdr_fs::testing::wait_until_async(CELL_LIMIT, "the operation to settle", || {
            let asked = !self.events.conflicts.lock_ignore_poison().is_empty();
            asked || !self.events.settled.lock_ignore_poison().is_empty()
        })
        .await;
        let conflicts = self.events.conflicts.lock_ignore_poison();
        assert!(
            conflicts.is_empty(),
            "it asked about a clash in an empty folder: {conflicts:?}"
        );
        let errors = self.events.errors.lock_ignore_poison();
        assert!(errors.is_empty(), "it stopped: {errors:?}");
        assert_eq!(
            self.events.complete.lock_ignore_poison().len(),
            1,
            "it says once that it's done"
        );
    }
}

/// Starts `op` the way the app does: by the drives' ids.
async fn start(op: PairOp, source: &Drive, dest: &Drive) -> Started {
    let events = Arc::new(CollectorEventSink::new());
    let sink = Arc::clone(&events) as Arc<dyn OperationEventSink>;
    let (from, items, to) = (source.id.clone(), picked(source), dest.id.clone());
    let place = |path: PathBuf| dest.place(&path).wire().into_owned();
    let folder = place(dest.folder.join(TO));
    let config = VolumeCopyConfig::default();
    let user = Initiator::User;
    let began = match op {
        PairOp::Copy => {
            let copy = suite_engine().start_volume_copy(sink, from, items, to, folder, config, user, None);
            copy.await
        }
        PairOp::Move => {
            let moved = suite_engine().start_volume_move(sink, from, items, to, folder, config, user, None);
            moved.await
        }
        PairOp::Compress => {
            let zip = place(dest.folder.join(TO).join(ZIP));
            let packed = suite_engine().start_volume_compress(sink, from, items, to, zip, config, None, user);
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
async fn take_out_the_archive(op: PairOp, dest: &Drive, lines: &mut Vec<String>) {
    if op != PairOp::Compress {
        return;
    }
    let its_line = format!("{TO}/{ZIP}\t");
    lines.retain(|line| !line.starts_with(&its_line));
    let bytes = read_all(&*dest.volume, &dest.folder.join(TO).join(ZIP)).await;
    assert_eq!(tree::in_zip(bytes), tree::whole(""), "what the archive holds");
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
    tree::assert_on_disk(where_is);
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
