//! Editing a server's file in the person's own app (#2577): the app's side of `cmdr-remote-edit`.
//!
//! The crate decides what a session does; this runs it. `host.rs` holds the sessions (`sessions.rs`),
//! `starting.rs` begins them, `actor.rs` runs one, `server.rs` reads the server's file, `put_back.rs` is the undo, `snapshot.rs` and `wire.rs` are
//! what the frontend sees, `in_zip.rs` says which files inside an archive open, and `outside.rs` is the seam to everything around (`app.rs` the app's
//! answers). This file is the door: opening, the person's actions, quitting, and the data wipe.
//!
//! `CLAUDE.md` has the must-knows.

mod actor;
mod app;
mod host;
mod in_zip;
mod outside;
mod platform;
mod put_back;
mod server;
mod sessions;
mod snapshot;
mod starting;
mod watch;
pub mod wire;

#[cfg(test)]
mod tests;

use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use cmdr_fs::app_path::{AppPathBuf, PathArithmetic as _};
use cmdr_fs::ignore_poison::IgnorePoison;
use cmdr_fs::volume::VolumeId;
use cmdr_fs::volume::host::same_place::PlaceLook;
use cmdr_operation_log::types::OperationId;
use cmdr_operations::{OperationEventSink, Operations, SaveLanded};
use cmdr_remote_edit::{
    Action, ConflictAnswer, Event, LogEntryId, Originals, QuitAnswer, SessionId, SessionStore, Status, StopHow, Ticket,
    UnsentReason,
};
use tauri::{AppHandle, Manager as _, Runtime};

use self::host::Host;
pub(crate) use self::host::WipeHeld;
use self::put_back::PutBacks;
use self::sessions::OpenRequest;
use self::wire::{
    OpenPathOutcome, PutBackCheck, PutBackOutcome, PutBackRefusal, PutBackTarget, RemoteEditActionError,
    RemoteEditComparison, RemoteEditConflictAnswer, RemoteEditListRequested, RemoteEditNotOpened,
    RemoteEditOpenOutcome, RemoteEditSide, RemoteEditStop, RemoteEdits, UnsentEdit,
};
use crate::file_system::default_app::{self, OpenPathError};
use crate::file_system::open_rules::RuleRole;
use crate::file_system::open_selection::{self, ClosedFile, OpenSelectionReport, StayedClosed};
use crate::volume_registry::{VolumeManager, app_path_routes_over_its_parent};

pub(crate) use self::sessions::Launch;

const LOG_TARGET: &str = "remote_edit";

/// `<app data>/remote-edits/`: the working copies and the sessions' records.
const SESSIONS_DIR: &str = "remote-edits";

/// How long a wipe waits for the launch's look at the kept copies, and for each session: reading a big copy
/// takes seconds. Past it the wipe is refused, which loses nothing.
const WIPE_PATIENCE: Duration = Duration::from_secs(60);

type Acted = Result<(), RemoteEditActionError>;

/// Editing files in the person's own apps. One per app: made at launch (`host_wiring/remote_edits.rs`),
/// kept as Tauri's managed state, and handed to whoever opens, lists, or guards edits.
pub(crate) struct RemoteEditing {
    volumes: &'static VolumeManager,
    /// `None` where working copies have no folder, so no file opens this way.
    running: Option<Running>,
}

struct Running {
    host: Arc<Host>,
    unseen: Arc<Mutex<Option<SessionId>>>,
    put_backs: PutBacks,
}

/// The versions first opened, in the OS's temp folder, one folder per install.
fn originals() -> Originals {
    Originals::new(crate::config::temp_root().join(format!("{}.originals", crate::config::app_identifier())))
}

/// The version kept from before edit `op_id`, for its undo.
pub(crate) async fn kept_original(op_id: &OperationId) -> Option<PathBuf> {
    let entry = LogEntryId::try_from(op_id.as_str().to_owned()).ok()?;
    let find = move || originals().find(&entry);
    tauri::async_runtime::spawn_blocking(find).await.ok().flatten()
}

/// The settings about editing servers' files changed, and `settings.json` holds the new ones.
pub(crate) fn follow_settings<R: Runtime>(app: &AppHandle<R>) {
    if let Some(editing) = RemoteEditing::of(app) {
        editing.settings_changed();
    }
}

impl RemoteEditing {
    /// The app's, once `setup()` made it.
    pub(crate) fn of<R: Runtime>(app: &AppHandle<R>) -> Option<Arc<Self>> {
        app.try_state::<Arc<Self>>().map(|editing| Arc::clone(&editing))
    }

    /// Opens nothing, for a run without a folder to work in.
    pub(crate) fn off(volumes: &'static VolumeManager) -> Self {
        Self { volumes, running: None }
    }

    /// Goes on with what the last run left, and takes new files from here on. The look at the kept
    /// copies runs in the background: it reads each one.
    pub(crate) fn start(
        app: &AppHandle,
        data_dir: &std::path::Path,
        volumes: &'static VolumeManager,
        engine: Operations,
    ) -> Self {
        let store = match SessionStore::new(data_dir.join(SESSIONS_DIR)) {
            Ok(store) => store,
            Err(e) => {
                log::warn!(target: LOG_TARGET, "no folder for working copies, so servers' files don't open: {:?}", e.kind());
                return Self::off(volumes);
            }
        };
        let unseen = Arc::default();
        let outside = Arc::new(app::App::new(app.clone(), Arc::clone(&unseen), volumes, engine));
        let host = starting::new_host(outside, store, originals());
        let for_arrivals = Arc::clone(&host);
        volumes.on_volume_arrival(move |id| for_arrivals.server_arrived(id));
        let for_launch = Arc::clone(&host);
        tauri::async_runtime::spawn_blocking(move || starting::launch(&for_launch));
        Self {
            volumes,
            running: Some(Running {
                host,
                unseen,
                put_backs: PutBacks::default(),
            }),
        }
    }

    fn host(&self) -> Option<&Arc<Host>> {
        self.running.as_ref().map(|running| &running.host)
    }

    /// The write engine put `op_id`'s original back, whoever asked for it.
    pub(crate) fn original_went_back(&self, op_id: &OperationId, volume: &VolumeId, landed: &SaveLanded) {
        if let Some(host) = self.host() {
            host.original_went_back(op_id, volume, landed);
        }
    }

    /// The place the file of edit `op_id` is on, while its session is there or ended in this run.
    pub(crate) fn place_of_edit(&self, op_id: &OperationId) -> Option<PlaceLook> {
        self.host()?.place_of_edit(op_id)
    }
}

// ── Opening ─────────────────────────────────────────────────────────────────────────────────────

/// A server's file that opens through a working copy.
#[derive(Debug, Clone)]
pub(crate) struct ServerFile {
    volume_id: VolumeId,
    path: AppPathBuf,
}

impl ServerFile {
    /// Its name, as the pane draws it.
    #[allow(dead_code, reason = "only macOS's and Windows' menus ask which apps open a name")]
    pub(crate) fn name(&self) -> String {
        snapshot::shown_name(&self.path)
    }

    /// Its path as the OS spells it, for one on this computer.
    #[allow(dead_code, reason = "only macOS's and Windows' menus ask")]
    pub(crate) fn native(&self) -> Option<PathBuf> {
        crate::app_text::native(&self.path.wire())
    }

    /// Whether it's inside a zip.
    #[allow(dead_code, reason = "only macOS's and Windows' menus ask")]
    pub(crate) fn is_in_a_zip(&self) -> bool {
        in_zip::is_inside_an_archive(&self.path)
    }
}

impl RemoteEditing {
    /// Whether the row at `path` on `volume_id` opens through a working copy: its volume says so
    /// (`Volume::opens_by_working_copy`), or it's inside a zip that takes saves (`in_zip.rs`). A
    /// file that's being edited already does even while its server is away.
    pub(crate) fn server_file(&self, volume_id: Option<&VolumeId>, path: &str) -> Option<ServerFile> {
        let (host, volume_id) = (self.host()?, volume_id?);
        let path = AppPathBuf::from_wire(path).ok()?;
        let is_routed = app_path_routes_over_its_parent(&path);
        if is_routed && !in_zip::may_take_saves(&path) {
            return None;
        }
        let volume = self.volumes.get(volume_id);
        let file = ServerFile {
            volume_id: volume_id.clone(),
            // One spelling per file, or a phone's file opened from its folder (`/DCIM/a.jpg`) and from a
            // search (`mtp://…/DCIM/a.jpg`) would be two sessions that conflict with each other.
            path: volume
                .as_ref()
                .map_or_else(|| path.clone(), |volume| volume.listing_path(&path)),
        };
        let opens = match volume {
            Some(volume) if is_routed => in_zip::drive_takes_saves(&*volume),
            Some(volume) => volume.opens_by_working_copy() && !volume.paths_are_os_visible(),
            None => host.is_editing(&file.volume_id, &file.path),
        };
        opens.then_some(file)
    }

    /// [`Self::server_file`], once a zip the person named by an extension of their own proved to be one: its name
    /// doesn't say.
    pub(crate) async fn confirmed_server_file(&self, volume_id: Option<&VolumeId>, path: &str) -> Option<ServerFile> {
        let file = self.server_file(volume_id, path)?;
        in_zip::is_a_zip(self.volumes, &file).await.then_some(file)
    }

    /// Whether a file inside a zip can be saved back as it is: a zip after all, and no password on the
    /// file. For "Open with", which hands an app a read-only copy where this says no.
    #[allow(dead_code, reason = "Linux has no \"Open with\" of Cmdr's")]
    pub(crate) async fn can_be_saved_back(&self, file: &ServerFile) -> bool {
        in_zip::can_be_saved_back(self.volumes, file).await
    }

    /// [`Self::server_file`] for a row whose volume the caller doesn't know: the one whose root holds it, the
    /// deepest where a server is saved twice.
    pub(crate) fn server_file_at(&self, path: &str) -> Option<ServerFile> {
        let asked = AppPathBuf::from_wire(path).ok()?;
        let volumes = self.volumes.list_volumes_with_handles();
        let (id, _) = volumes
            .into_iter()
            .filter(|(_, volume)| volume.opens_by_working_copy() && asked.starts_with(volume.root()))
            .max_by_key(|(_, volume)| volume.root().wire().len())?;
        self.server_file(Some(&id), path)
    }

    /// Fetches `file` (or finds the copy that's there) and hands it to `launch`. Returns at once:
    /// `remote-edit-open-ended` says how it went. `listed` shows it in the list right away.
    pub(crate) fn open(&self, file: ServerFile, listed: bool, launch: Launch) {
        let Some(host) = self.host() else { return };
        let request = OpenRequest {
            volume_id: file.volume_id,
            path: file.path,
            listed,
            launch,
        };
        let _ = host.again.send(request); // it lives as long as the app
    }

    /// Enter, a double-click, and the context menu's Open, for a server's file and any other
    /// (`default_app`). The person's rules decide the app, and a rule's app that's gone is said before
    /// anything is fetched.
    pub(crate) async fn open_path(
        &self,
        path: String,
        volume_id: Option<VolumeId>,
        ignore_rules: bool,
    ) -> Result<OpenPathOutcome, OpenPathError> {
        let Some(file) = self.confirmed_server_file(volume_id.as_ref(), &path).await else {
            match ignore_rules {
                true => default_app::open_with_default_app_ignoring_rules(path, volume_id).await?,
                false => default_app::open_with_default_app(path, volume_id).await?,
            }
            return Ok(OpenPathOutcome::Opened);
        };
        if !ignore_rules {
            default_app::check_rule_app(&path, RuleRole::Open).await?;
        }
        let launch: Launch = Box::new(move |copy| {
            Box::pin(async move {
                let opened = match crate::app_text::of_native(&copy) {
                    Some(copy) if ignore_rules => default_app::open_with_default_app_ignoring_rules(copy, None).await,
                    Some(copy) => default_app::open_with_default_app(copy, None).await,
                    None => Err(OpenPathError::NoPlainPath),
                };
                match opened {
                    Ok(()) => RemoteEditOpenOutcome::Opened,
                    Err(error) => RemoteEditOpenOutcome::NotOpened {
                        why: RemoteEditNotOpened::App { error },
                    },
                }
            })
        });
        self.open(file, false, launch);
        Ok(OpenPathOutcome::WorkingCopyOnItsWay)
    }

    /// Enter on several files. A server's file gets a working copy each; the rest go to
    /// `file_system::open_selection` together. A search-results pane mixes both, and its rows are found on
    /// their server by path.
    pub(crate) async fn open_selection(&self, paths: Vec<String>, volume_id: Option<VolumeId>) -> OpenSelectionReport {
        let is_a_volume = volume_id.as_ref().is_some_and(|id| self.volumes.get(id).is_some());
        let on_a_server = |path: &String| match self.server_file(volume_id.as_ref(), path) {
            None if !is_a_volume => self.server_file_at(path),
            file => file,
        };
        let files: Vec<Option<ServerFile>> = paths.iter().map(on_a_server).collect();
        if files.iter().all(Option::is_none) {
            return open_selection::open_selection(paths, volume_id).await;
        }

        let mut closed: Vec<Option<StayedClosed>> = Vec::new();
        let mut here = Vec::new();
        for (path, file) in paths.iter().zip(files) {
            let Some(file) = file else {
                here.push(path.clone());
                closed.push(None);
                continue;
            };
            // Before anything is fetched, so it's said with the others.
            closed.push(match default_app::check_rule_app(path, RuleRole::Open).await {
                Ok(()) => {
                    self.open(file, false, Box::new(|copy| Box::pin(launch_from_selection(copy))));
                    None
                }
                Err(OpenPathError::RuleAppMissing { extension, app_name }) => {
                    Some(StayedClosed::RuleAppMissing { extension, app_name })
                }
                Err(_) => Some(StayedClosed::TimedOut),
            });
        }
        let mut not_here = match here.is_empty() {
            true => Vec::new(),
            false => open_selection::open_selection(here, volume_id).await.stayed_closed,
        }
        .into_iter()
        .peekable();
        // Back in the order they were sent, which `open_selection` keeps for its own.
        let stayed_closed: Vec<ClosedFile> = paths
            .iter()
            .zip(closed)
            .filter_map(|(path, reason)| match reason {
                Some(reason) => Some(ClosedFile {
                    path: path.clone(),
                    reason,
                }),
                None => not_here.next_if(|closed| closed.path == *path),
            })
            .collect();
        OpenSelectionReport {
            opened: u32::try_from(paths.len() - stayed_closed.len()).unwrap_or(u32::MAX),
            stayed_closed,
        }
    }
}

/// The copy opens by a selection's rules, so a program among the files doesn't start.
async fn launch_from_selection(copy: PathBuf) -> RemoteEditOpenOutcome {
    let closed = match crate::app_text::of_native(&copy) {
        Some(copy) => {
            let report = open_selection::open_selection(vec![copy], None).await;
            report.stayed_closed.into_iter().next().map(|closed| closed.reason)
        }
        None => Some(StayedClosed::NoPlainPath),
    };
    closed.map_or(RemoteEditOpenOutcome::Opened, |reason| {
        RemoteEditOpenOutcome::NotOpened {
            why: not_opened_of(reason),
        }
    })
}

/// Why a copy stayed closed, as an open of one file says it.
fn not_opened_of(reason: StayedClosed) -> RemoteEditNotOpened {
    let error = match reason {
        StayedClosed::RunsWhenOpened => return RemoteEditNotOpened::RunsWhenOpened,
        StayedClosed::RuleAppMissing { extension, app_name } => OpenPathError::RuleAppMissing { extension, app_name },
        StayedClosed::NoPlainPath => OpenPathError::NoPlainPath,
        StayedClosed::TimedOut => OpenPathError::TimedOut,
        StayedClosed::Gone | StayedClosed::NoApp | StayedClosed::NotOnThisMac | StayedClosed::NotOpened => {
            OpenPathError::NotOpened { exit_code: None }
        }
    };
    RemoteEditNotOpened::App { error }
}

// ── The person's actions ────────────────────────────────────────────────────────────────────────

impl RemoteEditing {
    pub(crate) async fn list(&self) -> RemoteEdits {
        self.host().map(|host| host.list()).unwrap_or_default()
    }

    fn act(&self, id: &str, action: Action) -> Acted {
        let told = self.host().is_some_and(|host| host.tell(id, Event::Acted(action)));
        told.then_some(()).ok_or(RemoteEditActionError::SessionOver)
    }

    pub(crate) async fn upload_now(&self, id: &str) -> Acted {
        self.act(id, Action::UploadNow)
    }

    pub(crate) async fn set_auto_upload(&self, id: &str, enabled: bool) -> Acted {
        self.act(id, Action::SetAutoUpload(enabled))
    }

    pub(crate) async fn resolve_conflict(&self, id: &str, conflict: u64, answer: RemoteEditConflictAnswer) -> Acted {
        let answer = match answer {
            RemoteEditConflictAnswer::SaveMineAsCopy => ConflictAnswer::SaveMineAsCopy,
            RemoteEditConflictAnswer::ReplaceServers => ConflictAnswer::ReplaceServers,
            RemoteEditConflictAnswer::UseServers => ConflictAnswer::UseServers,
            RemoteEditConflictAnswer::DropPutBack => ConflictAnswer::DropPutBack,
        };
        let conflict = Ticket(conflict);
        self.act(id, Action::ResolveConflict { conflict, answer })
    }

    pub(crate) async fn accept_place(&self, id: &str, place: u64) -> Acted {
        let told = self.host().is_some_and(|host| host.accept_place(id, Ticket(place)));
        told.then_some(()).ok_or(RemoteEditActionError::SessionOver)
    }

    pub(crate) async fn save_as_copy(&self, id: &str) -> Acted {
        self.act(id, Action::SaveAsNewFile)
    }

    pub(crate) async fn stop(&self, id: &str, how: RemoteEditStop) -> Acted {
        let how = match how {
            RemoteEditStop::UploadFirst => StopHow::UploadFirst,
            RemoteEditStop::TrashEdit => StopHow::TrashEdit,
        };
        self.act(id, Action::Stop(how))
    }

    pub(crate) async fn comparison(&self, id: &str) -> Result<RemoteEditComparison, RemoteEditActionError> {
        let comparison = || {
            let host = self.host()?;
            let sessions = host.sessions.lock_ignore_poison();
            let live = sessions.find(id)?;
            let file = live.session.file()?;
            let copy = host.store.copy_path(&live.id, live.session.local_name()?);
            Some(RemoteEditComparison {
                mine: RemoteEditSide {
                    volume_id: cmdr_fs::volume::root_volume_id(),
                    path: crate::app_text::of_native(&copy)?,
                },
                server: RemoteEditSide {
                    volume_id: file.volume.clone(),
                    path: file.path.clone(),
                },
            })
        };
        comparison().ok_or(RemoteEditActionError::SessionOver)
    }

    pub(crate) async fn prepare_put_back(&self, target: PutBackTarget) -> Result<PutBackCheck, PutBackRefusal> {
        let running = self.running.as_ref().ok_or(PutBackRefusal::NoSuchEdit)?;
        running.put_backs.prepare(&running.host, target).await
    }

    pub(crate) async fn confirm_put_back(
        &self,
        check_id: &str,
        events: Arc<dyn OperationEventSink>,
    ) -> Result<PutBackOutcome, PutBackRefusal> {
        let running = self.running.as_ref().ok_or(PutBackRefusal::CheckOver)?;
        running.put_backs.confirm(&running.host, check_id, events).await
    }

    /// The likeliest file of a leftover, to show in the file manager.
    pub(crate) fn orphan_file(&self, id: &str) -> Option<PathBuf> {
        let sessions = self.host()?.sessions.lock_ignore_poison();
        let orphan = sessions.orphans.iter().find(|orphan| orphan.id.as_str() == id)?;
        orphan.files.first().cloned()
    }

    pub(crate) async fn trash_orphan(&self, id: &str) -> Acted {
        let host = self.host().ok_or(RemoteEditActionError::SessionOver)?;
        let id = SessionId::try_from(id.to_owned()).map_err(|_| RemoteEditActionError::SessionOver)?;
        let host = Arc::clone(host);
        tauri::async_runtime::spawn_blocking(move || host.trash_orphan(&id))
            .await
            .unwrap_or(Err(RemoteEditActionError::FilesStayed))
    }

    fn settings_changed(&self) {
        if let Some(host) = self.host() {
            host.settings_changed();
        }
    }

    /// The person is back at the main window. If a notification went out about a file that still needs them,
    /// the list opens on it. No desktop notification Cmdr can send says that it was clicked, and a click
    /// brings Cmdr to the front, so this is what a click comes to.
    pub(crate) fn main_window_focused(&self, app: &AppHandle) {
        use tauri_specta::Event as _;

        let Some(running) = self.running.as_ref() else { return };
        let Some(id) = running.unseen.lock_ignore_poison().take() else {
            return;
        };
        let needs_them = running
            .host
            .sessions
            .lock_ignore_poison()
            .find(id.as_str())
            .is_some_and(|live| {
                matches!(
                    live.session.status(),
                    Status::Conflict { .. }
                        | Status::Refused(_)
                        | Status::Unrecognized { .. }
                        | Status::Unsent {
                            reason: UnsentReason::Manual | UnsentReason::KeptForLater | UnsentReason::Emptied,
                            ..
                        }
                )
            });
        let session_id = id.as_str().to_owned();
        if needs_them && let Err(e) = (RemoteEditListRequested { session_id }).emit(app) {
            log::warn!(target: LOG_TARGET, "couldn't ask for the list of edited files: {e}");
        }
    }
}

// ── Quitting, and "Delete all Cmdr data" ────────────────────────────────────────────────────────

impl RemoteEditing {
    /// The files whose newest saves their server may lack, for the quit question and the data wipe.
    pub(crate) fn unsent(&self) -> Vec<UnsentEdit> {
        self.host()
            .map(|host| snapshot::unsent(&host.sessions.lock_ignore_poison(), &*host.outside))
            .unwrap_or_default()
    }

    /// Quitting: sends every unsent edit. [`Self::is_uploading`] says when that's over. Blocks briefly.
    pub(crate) fn upload_before_quitting(&self) {
        if let Some(host) = self.host() {
            host.quitting(QuitAnswer::UploadAndQuit);
        }
    }

    /// Quitting: stops what's uploading, and keeps every unsent edit for the next launch. Blocks briefly.
    pub(crate) fn keep_for_later(&self) {
        if let Some(host) = self.host() {
            host.quitting(QuitAnswer::KeepForLater);
        }
    }

    /// Whether an unsent edit is on its way.
    pub(crate) fn is_uploading(&self) -> bool {
        self.host().is_some_and(|host| host.is_busy())
    }
}

/// "Delete all Cmdr data" is about to remove the folder of working copies in `data_dir`. On `Err` nothing may
/// be deleted, and editing goes on. ❗ Also asked with editing off, or not there yet: an earlier run may have
/// left edits. Blocks.
pub(crate) fn let_go_for_wipe(editing: Option<&RemoteEditing>, data_dir: &std::path::Path) -> Result<(), WipeHeld> {
    match editing.and_then(RemoteEditing::host) {
        Some(host) => host.let_go_for_wipe(WIPE_PATIENCE),
        None => {
            let sessions = data_dir.join(SESSIONS_DIR);
            match SessionStore::folders_left(&sessions) {
                Ok(0) => Ok(()),
                Ok(_) | Err(_) => Err(WipeHeld::Left(sessions)),
            }
        }
    }
}
