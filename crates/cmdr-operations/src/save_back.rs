//! Saving a file edited in the person's own app back to its server: [`Operations::save_back`](crate::Operations::save_back)
//! uploads one immutable snapshot over the file, only while that's still the file the caller last
//! read or wrote, and [`Operations::save_beside`](crate::Operations::save_beside) puts it next to it under a name of its own.
//!
//! **One landing.** Both go through `archive_edit::place_local_file`, a remote zip edit's commit:
//! staged upload, guarded swap (`StagedWrite::only_over`), and a dropped server waited for at every
//! step. An edit's undo puts the kept original back the same way (`rollback.rs`), so everything
//! that replaces an edited file asks the same question right before it does.
//!
//! **Managed, on a lane of its own.** Each save is an operation the queue knows, so Cancel, Pause,
//! an eject, and quitting reach it like any other. Its lane is the FILE's, ❌ never the server's: a
//! save mustn't wait behind a big copy to the same server. `DETAILS.md` § "A save's lane".
//!
//! **No events.** A save reports to the observer it's given and answers with a typed
//! [`SaveOutcome`], ❌ never a `write-complete` or `write-error`: each of those would raise a toast
//! or a failed row per ⌘S. What it did is the editing session's to show.
//!
//! **The journal** hears of a landed save here, before the operation leaves the queue: one entry
//! per session, refreshed by each save (`cmdr_operation_log::writer::EditSave`).
//!
//! **A file inside a zip** goes through the zip edit engine instead (`save_back/in_zip.rs`), which
//! rewrites the zip and swaps it in whole. ❌ No second zip writer.
//!
//! `DETAILS.md` § "Saving an edited file back".

mod ending;
mod in_zip;
pub(crate) mod place;

use std::future::Future;
use std::path::{Path, PathBuf};
use std::pin::Pin;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use cmdr_fs::app_path::{AppName, AppPath, AppPathBuf, ListedFolder, PathArithmetic};
use cmdr_fs::ignore_poison::IgnorePoison;
use cmdr_fs::metadata::{AttributeState, CarriedMetadata, DosAttributes};
use cmdr_fs::numbered_names::split_extension;
use cmdr_fs::volume::host::same_place::PlaceLook;
use cmdr_fs::volume::{EntryKind, LaneKey, MutationEvent, RealPath, Volume, VolumeError, VolumeId};
use cmdr_operation_log::types::{Initiator, OperationId};
use cmdr_operation_log::writer::{EditOriginal, EditRecorded, EditSave};
use tokio::sync::oneshot;

use self::{in_zip::Around, place::knowing_the_place};
use crate::archive_edit::{
    Lands, PlaceError, Placed, RemoteCommitProgress, RemoteProgressObserver, StagedFile, StepError, Upload, Wears,
    archive_and_inner, carried_by, open_to_no_new_group, place_local_file, rerun_through_outages, zip_lane,
};
use crate::host::OperationVolumes;
use crate::in_flight_temps::may_be_filled;
use crate::journal;
use crate::manager::{Footprint, ManagedTaskGuard, OperationDescriptor, OperationSummaryText, place_of};
pub use crate::save_landed::SaveLanded;
use crate::state::WriteOperationState;
pub use crate::transfer::original_look::OriginalLook;
use crate::transfer::volume::{PathRole, label_of};
use crate::types::{
    DEFAULT_PROGRESS_INTERVAL_MS, RollbackSupport, WriteOperationError, WriteOperationPhase, WriteOperationType,
};

/// The permission bits a placed file keeps. ❌ Never setuid, setgid, or sticky: no copy Cmdr makes
/// carries those (`cmdr_fs::metadata::routed_mode`).
const KEPT_MODE_BITS: u32 = 0o777;

/// How many names [`Operations::save_beside`](crate::Operations::save_beside) tries before it gives up.
const NAME_ATTEMPTS: u32 = 100;

/// A save to upload over the file it was made from.
#[derive(Debug, Clone)]
pub struct SaveBack {
    /// The volume the file is on.
    pub volume_id: VolumeId,
    /// The file, as the person opened it. Where it's a link, the file it leads to is the one that's
    /// replaced, and the link stays.
    pub path: AppPathBuf,
    /// The LOCAL file to upload. ❗ It mustn't change until the save has ended: a snapshot, ❌ never
    /// the copy an editor may be writing.
    pub snapshot: PathBuf,
    /// The file on the server as the caller last read or wrote it: the only one this replaces.
    pub over: OriginalLook,
    /// What the volume led to then (`Volume::place_now`). Another place under its id counts as the
    /// server being away: a look alone can't tell a file there with the same size and date. `None`
    /// where the volume doesn't tell, or nobody asked it.
    pub place: Option<PlaceLook>,
    /// The editing session's journal entry. `None` journals nothing.
    pub entry: Option<EditEntry>,
}

/// Which journal entry a landed save belongs to.
#[derive(Debug, Clone)]
pub struct EditEntry {
    /// The session's operation id (`cmdr_operation_log::new_operation_id`), the same for each of its
    /// saves, and what [`KeptOriginals`](crate::host::KeptOriginals) is asked about at an undo.
    pub op_id: OperationId,
    /// Who edits the file.
    pub initiator: Initiator,
    /// Whether the version from before the session is kept.
    pub original: EditOriginal,
    /// The save is that version going back, which rolls the entry back.
    pub puts_original_back: bool,
}

/// What a running save reports.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SaveProgress {
    /// Bytes are on their way.
    Uploading {
        /// Bytes the server took so far.
        done: u64,
        /// All of them.
        total: u64,
    },
    /// Every byte is there, and the new file takes the old one's name.
    Finishing,
    /// The server went away, or doesn't answer: the save waits for it, and goes on by itself.
    WaitingForServer,
}

/// Hears a save's [`SaveProgress`], on whatever thread it happens: return at once.
pub(crate) type SaveProgressObserver = Arc<dyn Fn(SaveProgress) + Send + Sync>;

/// How a save ended.
#[derive(Debug, Clone)]
pub enum SaveOutcome {
    /// The snapshot is on the server, whole.
    Landed(SaveLanded),
    /// The file there isn't the one the save was made from any more, so it was left alone.
    OriginalChanged {
        /// The file there now, for the next save to go over once the person says so. `None` when
        /// it couldn't be read again.
        now: Option<OriginalLook>,
    },
    /// It was cancelled before anything of the server's changed.
    Canceled,
    /// The server is away and didn't come back while the save waited. In the rare case where it
    /// left in the middle of the landing, the save may have landed: the next one finds out, since
    /// the file there then isn't the one it expects.
    ServerAway,
    /// It can't be saved there, and trying again changes nothing by itself.
    Refused(SaveRefusal),
}

/// Why a save can't land.
#[derive(Debug, Clone)]
pub enum SaveRefusal {
    /// The server won't let this account write there, or the volume takes no writes.
    NoPermission,
    /// The server has no room for it.
    NoRoom,
    /// The file is gone from the server, or the folder it was in is.
    Gone,
    /// Something that's no file has its name now.
    NotAFile,
    /// It's a link to a file outside what Cmdr is connected to.
    LinkOutOfReach,
    /// The server can't give the new file exactly the old one's access, so more or fewer people
    /// could open it. Nothing was written.
    AccessWouldChange,
    /// The local snapshot can't be read.
    SnapshotUnreadable,
    /// The zip the file is in isn't there any more, or something else has its name.
    ZipGone,
    /// The zip can't be rewritten with every other file in it intact, or the file is
    /// encrypted in it now, which a save would undo. Nothing changed.
    ZipCantChange,
    /// This computer has no room to work on a server's zip.
    NoLocalRoom,
    /// Anything else, as every operation reports it. ❗ Look inside before a retry: when the landing
    /// stopped halfway, it names where the new bytes and the original are.
    Other(Box<WriteOperationError>),
}

/// A save on its way.
pub struct StartedSave {
    /// Its id, for [`Operations::cancel_operation`](crate::Operations::cancel_operation).
    pub operation_id: OperationId,
    ended: oneshot::Receiver<SaveOutcome>,
}

impl StartedSave {
    /// Waits for the save to end. `None` when it was cut off before it could say how: the app is
    /// quitting. Nobody knows then whether it landed.
    pub async fn ended(self) -> Option<SaveOutcome> {
        self.ended.await.ok()
    }
}

impl crate::Operations {
    /// Uploads `save.snapshot` over the file it was made from, landing only while that's still the
    /// file `save.over` describes. Cancel it with [`Self::cancel_operation`]: up to the landing
    /// rename, that leaves the server's file as it was and nothing beside it.
    ///
    /// The file keeps its own permission bits, ❌ never the snapshot's, and on a share its Hidden and
    /// System attributes, creation date, and Finder tags. Its name never holds half a file. A dropped server is waited for, as in any transfer, and everything is checked again
    /// once it's back.
    ///
    /// ❗ What the look can't tell apart, this can't either: on SFTP, a save by somebody else that
    /// keeps the size and falls into the same second. And between the last look and the rename
    /// behind it there's one round trip. Where the old file goes aside first (SFTP, WebDAV, a phone),
    /// a save that slips in there is kept beside the new one under a ` (recovered)` name, and the
    /// host hears of it (`KeptLeftover::NewerVersionKept`). Where one rename replaces it (SMB, NFS), it's replaced.
    pub fn save_back(&self, save: SaveBack, on_progress: SaveProgressObserver) -> StartedSave {
        self.start_save(
            &save.volume_id.clone(),
            &save.path.clone(),
            on_progress,
            move |running| Box::pin(async move { running.over_the_original(save).await }),
        )
    }

    /// Uploads `snapshot`, a local file that mustn't change until this has ended, as a new file beside
    /// the one it was made from, which needn't be there any more: `name (my edit).ext`, or `name (my edit 2).ext` and so on, whichever is free. It never replaces anything. The new
    /// file gets the edited one's permission bits. When that can't say any more (gone, unreadable),
    /// `was` does, the file as the caller last knew it, with a mode ([`OriginalLook::wearing`]) if it
    /// can: ❗ without one, the copy is its owner's alone. It isn't journaled:
    /// undoing it would delete what may be the only copy of the edit. `in_place`: [`SaveBack::place`].
    pub fn save_beside(
        &self,
        volume_id: VolumeId,
        beside: AppPathBuf,
        was: Option<OriginalLook>,
        in_place: Option<PlaceLook>,
        snapshot: PathBuf,
        on_progress: SaveProgressObserver,
    ) -> StartedSave {
        let place = beside.clone();
        self.start_save(&volume_id, &place, on_progress, move |running| {
            Box::pin(async move { running.beside(&beside, was, in_place.as_ref(), &snapshot).await })
        })
    }

    fn start_save(
        &self,
        volume_id: &VolumeId,
        place: &AppPath,
        on_progress: SaveProgressObserver,
        run: impl FnOnce(Running) -> Pin<Box<dyn Future<Output = SaveOutcome> + Send>> + Send + 'static,
    ) -> StartedSave {
        let operation_id = cmdr_operation_log::new_operation_id();
        let (tx, ended) = oneshot::channel();
        let answer = Answer {
            tx: Some(tx),
            running: false,
        };
        let state = Arc::new(self.new_operation_state(Duration::from_millis(DEFAULT_PROGRESS_INTERVAL_MS)));
        let (lane, footprint) = turn_at_edited_file(self.host().volumes(), volume_id, place);
        let descriptor = OperationDescriptor {
            operation_id: operation_id.clone(),
            operation_type: WriteOperationType::Edit,
            lanes: vec![lane],
            volume_ids: vec![volume_id.clone()],
            summary: OperationSummaryText {
                source: label_of(place),
                destination: place.parent().map(|folder| folder.wire().into_owned()),
                items: None,
            },
            footprint,
            rollback_support: RollbackSupport::WholeFileSave,
            preview_id: None,
            reverses: None,
        };

        let (id, volume_id) = (operation_id.clone(), volume_id.clone());
        let (for_op, name) = (Arc::clone(&state), label_of(place));
        let deferred = move |ops: crate::Operations| -> Pin<Box<dyn Future<Output = ()> + Send>> {
            Box::pin(async move {
                let guard = ManagedTaskGuard::new(ops.manager(), id.clone());
                let answer = answer.runs();
                let progress = report_to(&for_op, &id, name, on_progress);
                let aborted = for_op.backend_abort.clone();
                let running = Running {
                    ops: ops.clone(),
                    volume: for_op.volume(&volume_id),
                    volume_id,
                    state: for_op,
                    progress,
                };
                // Tier 2 is the quit's deadline: the upload is let go where it stands, its temp
                // stays recorded for the next launch's sweep, and nobody hears an outcome.
                let outcome = tokio::select! {
                    biased;
                    outcome = run(running) => Some(outcome),
                    () = aborted.cancelled() => None,
                };
                guard.disarm();
                ops.manager().on_settled(&id);
                // ❗ Only once it's off the queue: a caller that starts the next save would
                // otherwise wait behind this one's lane.
                answer.give(outcome);
            })
        };
        self.manager().spawn_managed(descriptor, state, Box::new(deferred));
        StartedSave { operation_id, ended }
    }
}

/// What keeps two saves of one edited file, or a save and the edit's undo, taking turns, while nothing
/// else waits for either: the lane in line, and the footprint past it, since "Start now" skips lanes.
/// For a file inside a zip both are the ZIP's, which every edit of that zip has. `DETAILS.md` §
/// "A save's lane".
pub(crate) fn turn_at_edited_file(
    volumes: &dyn OperationVolumes,
    volume_id: &VolumeId,
    path: &AppPath,
) -> (LaneKey, Footprint) {
    let volume = volumes.get(volume_id);
    let rewriting = |file: &AppPath| Footprint::editing(place_of(volume.as_deref(), file));
    if let Some((archive, inner)) = archive_and_inner(path)
        && !inner.is_empty()
    {
        return (zip_lane(&archive), rewriting(&archive));
    }
    let lane = LaneKey::new(format!("edited-file:{}:{}", volume_id.as_str(), path.wire()));
    (lane, rewriting(path))
}

/// Whoever waits for the save's outcome. One that's dropped before the save ever ran (cancelled
/// while an eject held it back) says so.
struct Answer {
    tx: Option<oneshot::Sender<SaveOutcome>>,
    running: bool,
}

impl Answer {
    fn runs(mut self) -> Self {
        self.running = true;
        self
    }

    fn give(mut self, outcome: Option<SaveOutcome>) {
        if let (Some(tx), Some(outcome)) = (self.tx.take(), outcome) {
            let _ = tx.send(outcome);
        }
    }
}

impl Drop for Answer {
    fn drop(&mut self) {
        if !self.running
            && let Some(tx) = self.tx.take()
        {
            let _ = tx.send(SaveOutcome::Canceled);
        }
    }
}

/// Turns what the upload and the outage waits say into [`SaveProgress`], and keeps the queue's
/// counters in step.
fn report_to(
    state: &Arc<WriteOperationState>,
    operation_id: &OperationId,
    name: Option<String>,
    on_progress: SaveProgressObserver,
) -> RemoteProgressObserver {
    let last = Arc::new(Mutex::new(SaveProgress::Finishing));
    let (waits_tell, latest) = (Arc::clone(&on_progress), Arc::clone(&last));
    state.outage.on_change(move |waiting| {
        waits_tell(match waiting {
            true => SaveProgress::WaitingForServer,
            false => *latest.lock_ignore_poison(),
        });
    });
    let (scope, id) = (state.shared_scope(), operation_id.clone());
    Arc::new(move |progress| {
        let (said, phase, done, total) = match progress {
            RemoteCommitProgress::Transferring {
                bytes_done: done,
                bytes_total: total,
            } => (
                SaveProgress::Uploading { done, total },
                WriteOperationPhase::Transferring,
                done,
                total,
            ),
            RemoteCommitProgress::Finishing => (SaveProgress::Finishing, WriteOperationPhase::FinishingTransfer, 0, 0),
        };
        *last.lock_ignore_poison() = said;
        scope.status().update(&id, phase, name.clone(), 0, 1, done, total);
        on_progress(said);
    })
}

/// One admitted save.
struct Running {
    ops: crate::Operations,
    /// `None` when nothing serves the id any more.
    volume: Option<Arc<dyn Volume>>,
    volume_id: VolumeId,
    state: Arc<WriteOperationState>,
    progress: RemoteProgressObserver,
}

impl Running {
    async fn over_the_original(self, save: SaveBack) -> SaveOutcome {
        let Some(volume) = &self.volume else {
            return SaveOutcome::ServerAway;
        };
        let placing = Placing {
            state: &self.state,
            volume,
            volume_id: &self.volume_id,
            path: &save.path,
            local: &save.snapshot,
            progress: Some(&self.progress),
        };
        if let Some(ended) = self.leads_elsewhere(&placing, save.place.as_ref()).await {
            return ended;
        }
        let mut outcome = knowing_the_place(volume, Box::pin(placing.over(save.over)).await).await;
        if let (SaveOutcome::Landed(landed), Some(entry)) = (&mut outcome, save.entry) {
            landed.entry = Some(self.record(&save.path, landed.look, entry).await);
        }
        outcome
    }

    /// The database is waited for on a blocking thread, ❗ and before the save leaves the queue.
    async fn record(&self, path: &AppPath, look: OriginalLook, entry: EditEntry) -> EditRecorded {
        let log = self.ops.operation_log().clone();
        let (dir, name) = journal::edited_file_place(path);
        let save = EditSave {
            op_id: entry.op_id,
            initiator: entry.initiator,
            volume_id: self.volume_id.clone(),
            dir,
            name,
            size: look.size().map(|size| size as i64),
            mtime: look.modified_at().map(|date| date as i64),
            saved_at: journal::now_secs(),
            original: entry.original,
            puts_original_back: entry.puts_original_back,
        };
        let runtime = self.state.scope().host().runtime();
        runtime
            .spawn_blocking(move || log.record_edit_save(save))
            .await
            .unwrap_or(EditRecorded::NotRecorded)
    }

    async fn beside(
        self,
        beside: &AppPath,
        was: Option<OriginalLook>,
        in_place: Option<&PlaceLook>,
        snapshot: &Path,
    ) -> SaveOutcome {
        let Some(volume) = &self.volume else {
            return SaveOutcome::ServerAway;
        };
        let placing = Placing {
            state: &self.state,
            volume,
            volume_id: &self.volume_id,
            path: beside,
            local: snapshot,
            progress: Some(&self.progress),
        };
        if let Some(ended) = self.leads_elsewhere(&placing, in_place).await {
            return ended;
        }
        knowing_the_place(volume, Box::pin(placing.beside(was)).await).await
    }
}

/// One local file on its way to a server, with everything a save and an edit's undo share.
pub(crate) struct Placing<'a> {
    pub(crate) state: &'a Arc<WriteOperationState>,
    pub(crate) volume: &'a Arc<dyn Volume>,
    pub(crate) volume_id: &'a VolumeId,
    /// The file as the person knows it.
    pub(crate) path: &'a AppPath,
    pub(crate) local: &'a Path,
    pub(crate) progress: Option<&'a RemoteProgressObserver>,
}

/// The file a save goes over, as it's there now.
struct Original {
    /// Where it really is: [`Placing::path`] with every link followed.
    at: AppPathBuf,
    wore: Worn,
}

/// What a file on the server wears, for the one that takes its place or lands beside it.
// DEFAULT-OK: nothing is known of it, so the server's own defaults are all there is.
#[derive(Clone, Default)]
struct Worn {
    attributes: Option<AttributeState>,
    /// The mode for a copy of a file that can't say what it wears any more.
    last_known_mode: Option<u32>,
    carried: CarriedMetadata,
    at: Option<AppPathBuf>, // where it really is, when a link was followed to it
}

impl Worn {
    /// What's left to go by for a copy of a file that's gone, or that can't be read: the mode it had
    /// when the caller last saw it, without what only its group had, since nobody can say any more
    /// which group that was. ❗ With none known, it's its owner's alone, ❌ never the server's
    /// default, which others read.
    fn last_known(was: Option<OriginalLook>) -> Self {
        let mode = was.and_then(|was| was.mode()).unwrap_or(0o600);
        Self {
            last_known_mode: Some(open_to_no_new_group(mode)),
            ..Self::default()
        }
    }
}

impl Placing<'_> {
    /// Replaces the file `look` describes, ❗ and no other.
    pub(crate) async fn over(&self, look: OriginalLook) -> SaveOutcome {
        if let Some(why) = self.cant_start() {
            return SaveOutcome::Refused(why);
        }
        match self.zip_around().await {
            Around::Zip(zip) => return Box::pin(self.over_in(&zip, look)).await,
            Around::Nothing => {}
            Around::Ended(ended) => return *ended,
        }
        // Asked before a byte is uploaded for nothing. The landing asks again.
        let found = rerun_through_outages(self.state, &[self.volume], self.path, || self.find_original(look)).await;
        let original = match found {
            Ok(Ok(original)) => original,
            Ok(Err(ended)) => return ended,
            Err(stopped) => return self.ended(stopped, self.path).await,
        };
        let Original { at, wore } = original;
        let upload = upload_of(self.local, Lands::OverOriginal(look), wore.clone(), &at);
        let placed = place_local_file(self.volume, self.volume_id, upload, &at, self.state, self.progress);
        match Box::pin(placed).await {
            Ok(Placed::AsAsked(staged)) => {
                self.tell_the_pane(&at).await;
                SaveOutcome::Landed(landed(*staged, self.path.to_owned(), wore.attributes))
            }
            Ok(Placed::AccessWouldChange) => SaveOutcome::Refused(SaveRefusal::AccessWouldChange),
            // Unreachable: every upload here says what it wears, so it says what it staged.
            Ok(Placed::Unasked(_)) => SaveOutcome::OriginalChanged { now: None },
            Err(stopped) => self.ended(stopped, &at).await,
        }
    }

    /// The landing told the folder the file really is in. A pane that stands on it under another
    /// name (a phone's `/sdcard`, a folder link) hears of the new size and date here.
    async fn tell_the_pane(&self, landed_at: &AppPath) {
        if landed_at == self.path {
            return;
        }
        if let (Some(folder), Some(name)) = (self.path.parent(), self.path.file_name()) {
            let changed = MutationEvent::Modified(name.wire().into_owned());
            self.volume.notify_mutation(self.volume_id, folder, changed).await;
        }
    }

    /// Lands it beside [`Self::path`], under the first free name. `was`: that file as the caller last
    /// knew it.
    async fn beside(&self, was: Option<OriginalLook>) -> SaveOutcome {
        if let Some(why) = self.cant_start() {
            return SaveOutcome::Refused(why);
        }
        match self.zip_around().await {
            Around::Zip(zip) => return Box::pin(self.beside_in(&zip)).await,
            Around::Nothing => {}
            Around::Ended(ended) => return *ended,
        }
        let volumes = [self.volume];
        let found = rerun_through_outages(self.state, &volumes, self.path, || self.what_it_wears(was));
        let wore = match found.await {
            Ok(wore) => wore,
            Err(stopped) => return self.ended(stopped, self.path).await,
        };
        for attempt in 1..=NAME_ATTEMPTS {
            let Some(name) = my_edit_beside(self.path, attempt) else {
                break;
            };
            match rerun_through_outages(self.state, &volumes, &name, || self.is_free(&name)).await {
                Ok(true) => {}
                Ok(false) => continue,
                Err(stopped) => return self.ended(stopped, &name).await,
            }
            let of = wore.at.as_deref().unwrap_or(self.path);
            let upload = upload_of(self.local, Lands::OnAFreeName, wore.clone(), of);
            let placed = place_local_file(self.volume, self.volume_id, upload, &name, self.state, self.progress);
            match Box::pin(placed).await {
                Ok(Placed::AsAsked(staged)) => {
                    // A new file is this account's, which is nobody's surprise.
                    let landed = SaveLanded {
                        owner_changed: false,
                        ..landed(*staged, name, wore.attributes)
                    };
                    return SaveOutcome::Landed(landed);
                }
                // Somebody took the name while it uploaded: it's theirs, and the next one is tried.
                Ok(Placed::Unasked(_) | Placed::AccessWouldChange)
                | Err(PlaceError::Op(WriteOperationError::DestinationExists { .. })) => {}
                Err(stopped) => return self.ended(stopped, &name).await,
            }
        }
        SaveOutcome::Refused(SaveRefusal::Other(Box::new(WriteOperationError::DestinationExists {
            path: self.path.wire().into_owned(),
        })))
    }

    fn cant_start(&self) -> Option<SaveRefusal> {
        if !self.volume.is_writable() {
            return Some(SaveRefusal::NoPermission);
        }
        self.snapshot_size()
            .is_none()
            .then_some(SaveRefusal::SnapshotUnreadable)
    }

    fn snapshot_size(&self) -> Option<u64> {
        let metadata = cmdr_fs::disk::metadata(self.local).ok()?;
        metadata.is_file().then_some(metadata.len())
    }

    /// Where the file really is and what it wears, or how the save ends without an upload.
    async fn find_original(&self, look: OriginalLook) -> Result<Result<Original, SaveOutcome>, StepError> {
        let refused = |why| Ok(Err(SaveOutcome::Refused(why)));
        let fault = |error| StepError::at(self.path, PathRole::Destination, error);
        let at = match self.volume.resolved_path(self.path).await {
            RealPath::At(real) => real,
            RealPath::NotThere => return Ok(Err(self.gone().await)),
            // Nothing is known of where it leads, which only matters where it's a link itself:
            // ❌ never replace that with a file.
            RealPath::CantSay => match self.volume.entry_kind(self.path).await {
                Ok(EntryKind::Symlink) => return refused(SaveRefusal::LinkOutOfReach),
                Ok(_) => self.path.to_owned(),
                Err(VolumeError::NotFound(_)) => return Ok(Err(self.gone().await)),
                Err(error) => return Err(fault(error)),
            },
        };
        let live = match self.volume.fresh_metadata(&at).await {
            Ok(live) => live,
            Err(VolumeError::NotFound(_)) => return Ok(Err(self.gone().await)),
            Err(error) => return Err(fault(error)),
        };
        if live.is_directory {
            return refused(SaveRefusal::NotAFile);
        }
        if !look.is_still(&live) {
            let now = Some(OriginalLook::of(&live));
            return Ok(Err(SaveOutcome::OriginalChanged { now }));
        }
        let attributes = match self.volume.read_attributes(&at).await {
            Ok(state) => Some(state),
            Err(VolumeError::NotSupported) => None,
            Err(VolumeError::NotFound(_)) => return Ok(Err(self.gone().await)),
            Err(error) => return Err(fault(error)),
        };
        // An SMB server may well let a file marked Read-only be replaced by a rename, which no app
        // that saves in place could do.
        if attributes.is_some_and(|state| state.dos.contains(DosAttributes::READ_ONLY)) {
            return refused(SaveRefusal::NoPermission);
        }
        let carried = carried_by(self.volume.as_ref(), &at, live.size).await.map_err(fault)?;
        let wore = Worn {
            attributes,
            carried,
            ..Worn::default()
        };
        Ok(Ok(Original { at, wore }))
    }

    /// Nothing is at the file's name. ❗ That isn't always gone: an earlier save may have been cut
    /// off with the file set aside, and the sweep that puts it back runs beside us once the volume
    /// returns. Then the volume counts as away, and the next try finds the file.
    async fn gone(&self) -> SaveOutcome {
        self.gone_at(self.path, SaveRefusal::Gone).await
    }

    /// [`Self::gone`] for what a save replaces at `path`: the file, or the zip around it.
    async fn gone_at(&self, path: &AppPath, why: SaveRefusal) -> SaveOutcome {
        let real_folder = match path.parent() {
            Some(folder) => self.volume.resolved_path(folder).await.known(),
            None => None,
        };
        let real = real_folder
            .zip(path.file_name())
            .and_then(|(folder, name)| ListedFolder::new(&folder).join(name).ok());
        let is_set_aside = [Some(path), real.as_deref()]
            .into_iter()
            .flatten()
            .any(|path| may_be_filled(self.state, self.volume_id, path));
        // The sweep may have settled it since the look.
        if is_set_aside || self.volume.fresh_metadata(path).await.is_ok() {
            return SaveOutcome::ServerAway;
        }
        SaveOutcome::Refused(why)
    }

    /// What the edited file wears, for a copy beside it. It may be gone, unreadable, or behind a link
    /// that leads nowhere: then `was`, the file as the caller last knew it.
    async fn what_it_wears(&self, was: Option<OriginalLook>) -> Result<Worn, StepError> {
        let real = self.volume.resolved_path(self.path).await.known();
        let at = real.as_deref().unwrap_or(self.path);
        let fault = |error| Err(StepError::at(self.path, PathRole::Destination, error));
        let attributes = match self.volume.read_attributes(at).await {
            Ok(state) if state.kind == EntryKind::File => Some(state),
            Err(error) if error.transport_fault().is_some() => return fault(error),
            // It has no such thing for any file.
            Err(VolumeError::NotSupported) => return Ok(Worn::default()),
            Ok(_) | Err(_) => return Ok(Worn::last_known(was)),
        };
        let carried = match carried_by(self.volume.as_ref(), at, None).await {
            Ok(carried) => carried,
            Err(error) if error.transport_fault().is_some() => return fault(error),
            Err(_) => CarriedMetadata::default(),
        };
        Ok(Worn {
            attributes,
            carried,
            last_known_mode: None,
            at: real,
        })
    }

    async fn is_free(&self, name: &AppPath) -> Result<bool, StepError> {
        match self.volume.entry_kind(name).await {
            Ok(_) => Ok(false),
            Err(VolumeError::NotFound(_)) => Ok(true),
            Err(error) => Err(StepError::at(name, PathRole::Destination, error)),
        }
    }
}

/// `local`, landing where `lands` says and wearing what the file at `access_of` does.
///
/// ❌ No reason against rolling back: a save is one of many behind its session's entry, which says by
/// itself whether there's an original to put back.
fn upload_of<'a>(local: &'a Path, lands: Lands, wore: Worn, access_of: &'a AppPath) -> Upload<'a> {
    let Worn {
        attributes,
        last_known_mode,
        carried,
        ..
    } = wore;
    let mode = attributes.and_then(|wore| wore.mode).or(last_known_mode);
    let mode = mode.map(|mode| mode & KEPT_MODE_BITS);
    let wears = Wears {
        mode,
        owner: attributes.and_then(|wore| wore.owner),
        dos: attributes.map_or(DosAttributes::NONE, |wore| wore.dos),
        carried,
    };
    Upload::wearing(local, lands, wears, access_of)
}

/// `staged`, landed at `path` in place of a file that `wore` this.
fn landed(staged: StagedFile, path: AppPathBuf, wore: Option<AttributeState>) -> SaveLanded {
    let wears = staged.attributes;
    let differ = |a: Option<_>, b: Option<_>| a.is_some() && b.is_some() && a != b;
    SaveLanded {
        look: staged.look,
        path,
        owner_changed: staged.changed_hands || differ(wore.and_then(|w| w.owner), wears.and_then(|w| w.owner)),
        mode_changed: wore
            .and_then(|w| w.mode)
            .is_some_and(|mode| wears.and_then(|w| w.mode) != Some(mode)),
        unsure: staged.unsure,
        place: None,
        place_seen_at: crate::rt::now(),
        entry: None,
    }
}

/// `site.conf` as `site (my edit).conf`, then `site (my edit 2).conf`: the `attempt`-th name for a
/// copy of `path`'s edit, in its folder. `None` when the folder can't hold it.
fn my_edit_beside(path: &AppPath, attempt: u32) -> Option<AppPathBuf> {
    let name = path.file_name()?.wire();
    let (stem, extension) = split_extension(&name);
    let mark = match attempt {
        0 | 1 => " (my edit)".to_owned(),
        n => format!(" (my edit {n})"),
    };
    let name = match extension {
        Some(extension) => format!("{stem}{mark}.{extension}"),
        None => format!("{stem}{mark}"),
    };
    let name = AppName::from_listed_text(&name).ok()?;
    ListedFolder::new(path.parent().unwrap_or(path)).join(&name).ok()
}

#[cfg(test)]
#[path = "save_back_tests.rs"]
mod tests;
