//! `list_dir`'s live source: ONE bounded readdir through the volume's provider,
//! for a connected volume whose drive index can't answer (it has none, or it
//! doesn't list the folder). The rules and why each exists:
//! `tools/DETAILS.md` § The location contract.
//!
//! Three layers, each testable alone, then [`answer_live`] shapes the result:
//!
//! - `gate.rs`, `gate_local`: what the read may touch, checked BEFORE it
//!   touches it.
//! - [`run_bounded`]: the read runs as its own task, one per volume at a time,
//!   past a deadline first asked to stop and then ABANDONED (a thread stuck in a
//!   kernel call can't be cancelled), and raced against the turn's cancel.
//! - [`read_live`]: the production read, gate then `cmdr_listing::entries_as_stored`
//!   (the pane's own open, which also finds a typed path's stored spelling). A
//!   path crossing into an archive gates the archive's own path, then lists
//!   through the pane's archive-aware resolve ([`LiveRoute`]).

use std::collections::HashSet;
use std::future::Future;
use std::path::Path;
use std::pin::Pin;
use std::sync::{Arc, LazyLock, Mutex};
use std::time::Duration;

use cmdr_fs::app_path::{AppPath, AppPathBuf};
use cmdr_fs::archive_format::archive_boundary_candidate_at;
use cmdr_fs::entry::FileEntry;
use cmdr_fs::volume::{ResolvedVolume, RoutedKind, Volume, VolumeError};
use tokio::time::{Instant, sleep_until};
use tokio_util::sync::CancellationToken;

use cmdr_index::Freshness;

pub(crate) use super::gate::GatePolicy;
use super::gate::{LiveTarget, gate};
use super::{
    ChildEntry, Coverage, ListDirResult, ListOptions, ListSource, RowKind, SizeClaim, VolumeView, sort_and_page,
    to_value,
};
use crate::ignore_poison::IgnorePoison;
use crate::index_host::index;
use crate::location::Location;
use crate::location::miss::{LocationMissResult, MissToken};
use crate::location::resolve::{ResolvedLocation, VolumeFacts};
use crate::tools::resources::indexing::{format_number, status_token};
use crate::tools::{ToolError, ToolResult};

/// The most entries a live read keeps. A hostile folder (200,000 build
/// artifacts) must not become a 200,000-row sort for a page of 50.
pub(crate) const LIVE_ENTRY_CAP: usize = 10_000;

/// The timeout policy, as values so the tests can shrink them. The shape of
/// `inspect_file`'s `RunnerConfig`, for one read instead of many.
#[derive(Debug, Clone, Copy)]
pub(crate) struct LiveReadConfig {
    /// The read's whole budget, cooperative window plus grace.
    pub timeout: Duration,
    /// How long after the read is asked to stop it may still answer before it's
    /// abandoned. Shorter than `timeout`.
    pub cancel_grace: Duration,
}

/// Production budgets: a folder of 10,000 entries over a slow share lists well
/// inside this, and a wedged mount stops costing the turn after it.
pub(crate) const LIVE_READ: LiveReadConfig = LiveReadConfig {
    timeout: Duration::from_secs(10),
    cancel_grace: Duration::from_secs(1),
};

/// Why the privacy gate refused.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum PrivacyGate {
    /// The Full Disk Access question is still open, so touching a guarded place
    /// would stack a macOS prompt on top of it. Nothing was read.
    Pending,
    /// macOS privacy refused a read Cmdr attempted.
    Refused,
}

/// Why a live read didn't answer in time.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Stall {
    /// The read ran out its budget and was abandoned.
    Deadline,
    /// An earlier live read on this volume is still waiting for it, so this one
    /// didn't start.
    Busy,
    /// The volume dropped out from under the read (disconnected, timed out).
    Failed,
}

/// Another live volume, for telling a link that leaves this one where it lands.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct OtherVolume {
    pub volume_id: String,
    pub name: String,
    pub root: String,
}

/// What a live read answers instead of rows.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum LiveMiss {
    NeedsDiskAccess(PrivacyGate),
    Unreachable(Stall),
    NotFound,
    /// The target is there but holds no folder to list: a file.
    NotAFolder,
    /// The target is, or goes through, an archive inside an archive
    /// (`VolumeError::NestedArchive`), which Cmdr can't browse yet (#1549).
    NestedArchive,
    /// The target is a multi-part archive (a RAR set) whose later part `part`
    /// isn't beside it (`VolumeError::MissingArchivePart`): the volume answers
    /// fine, the set is incomplete.
    MissingArchivePart {
        part: String,
    },
    /// The target is a link that leads off this volume: refused, never followed.
    LeadsOffVolume {
        to: Option<OtherVolume>,
        path: String,
    },
    /// The index's scanner skips a folder on the way to the target on purpose.
    Excluded {
        name: String,
    },
    PermissionDenied,
    Cancelled,
}

impl LiveMiss {
    /// This miss as the location contract's one wire shape. `reconnects`: the volume is a
    /// session Cmdr owns ([`reconnects`]), so a dropped read is worth waiting out.
    pub(crate) fn into_result(self, location: &Location, volume_name: &str, reconnects: bool) -> LocationMissResult {
        let (token, detail) = match self {
            LiveMiss::NeedsDiskAccess(PrivacyGate::Pending) => (
                MissToken::NeedsDiskAccess,
                "Reading this folder would make macOS ask for permission while Cmdr's Full Disk Access question is still open, so Cmdr didn't read it. Tell the user to answer that question in Cmdr first.".to_string(),
            ),
            LiveMiss::NeedsDiskAccess(PrivacyGate::Refused) => (
                MissToken::NeedsDiskAccess,
                "macOS privacy settings refused Cmdr this folder. Tell the user they can grant Full Disk Access in System Settings › Privacy & Security.".to_string(),
            ),
            LiveMiss::Unreachable(Stall::Deadline) => (
                MissToken::Unreachable,
                format!(
                    "{volume_name} didn't answer within {} seconds, so Cmdr stopped waiting. Tell the user it seems unresponsive; retrying right away won't help.",
                    LIVE_READ.timeout.as_secs()
                ),
            ),
            LiveMiss::Unreachable(Stall::Busy) => (
                MissToken::Unreachable,
                format!(
                    "An earlier read on {volume_name} is still waiting for it to answer, so this one didn't start. Tell the user it seems unresponsive; retrying right away won't help."
                ),
            ),
            // A session Cmdr owns that drops mid-read comes back on its own (the frontend's
            // backoff loop), so the miss points at the way to wait for it rather than at the
            // user. Telling the model to "tell the user" here is how a NAS that reconnected
            // nine seconds later was written off for the whole answer.
            LiveMiss::Unreachable(Stall::Failed) if reconnects => (
                MissToken::Unreachable,
                format!(
                    "{volume_name} stopped answering while Cmdr read it, so its connection probably dropped, and Cmdr is reconnecting it. Call `connect_volume` with volumeId `{}` if you have it, which waits for the reconnect; otherwise wait a few seconds. Then read this again. If it doesn't come back, tell the user it seems disconnected.",
                    location.volume_id
                ),
            ),
            LiveMiss::Unreachable(Stall::Failed) => (
                MissToken::Unreachable,
                format!("{volume_name} stopped answering while Cmdr read it. Tell the user it may have disconnected."),
            ),
            LiveMiss::NotFound => (
                MissToken::NotFound,
                format!("Nothing is at this path on {volume_name}. List its parent folder to check the spelling."),
            ),
            // A file read as a dropped volume sent the model off to tell the user their
            // boot disk had disconnected.
            LiveMiss::NotAFolder => (
                MissToken::NotAFolder,
                "This path is a file, so there's no folder to list. Call `inspect_file` to read about it, or list its parent folder.".to_string(),
            ),
            LiveMiss::NestedArchive => (
                MissToken::NotAFolder,
                "This path is an archive inside another archive, and Cmdr can't open one of those yet (getcmdr/cmdr#1549), so there's no folder to list. Call `inspect_file` to read about it, or list the folder holding it.".to_string(),
            ),
            // Read as a dropped volume, it would send the model off to report a
            // disconnect; the fix is the user's: bring the part back.
            LiveMiss::MissingArchivePart { part } => (
                MissToken::NotFound,
                format!(
                    "This archive is one part of a multi-part set, and its part `{part}` isn't in the same folder, so Cmdr can't list it. Tell the user to put that part back beside it."
                ),
            ),
            LiveMiss::LeadsOffVolume { to: Some(to), path } => (
                MissToken::NotFound,
                format!(
                    "This path is a link to `{path}` on {}, so it isn't read here. List that path with volumeId `{}` instead.",
                    to.name, to.volume_id
                ),
            ),
            LiveMiss::LeadsOffVolume { to: None, path } => (
                MissToken::NotFound,
                format!("This path is a link to `{path}`, outside {volume_name}, so Cmdr doesn't follow it."),
            ),
            LiveMiss::Excluded { name } => (
                MissToken::Excluded,
                format!(
                    "`{name}` is system data the drive index leaves out on purpose, so Cmdr doesn't list it either."
                ),
            ),
            LiveMiss::PermissionDenied => (
                MissToken::PermissionDenied,
                "The folder's own permissions don't let Cmdr read it. Full Disk Access won't change that; whoever owns the folder can.".to_string(),
            ),
            LiveMiss::Cancelled => (
                MissToken::Cancelled,
                "The user stopped this turn while the folder was being read.".to_string(),
            ),
        };
        LocationMissResult::on(location, token, detail)
    }
}

/// A listing's error as a live miss. Typed on the variant, never its message.
/// `path` is the folder's native path, `None` where it has none (a provider's
/// URL): only a local folder's denial can be the OS's privacy gate.
fn volume_miss(error: &VolumeError, path: Option<&Path>, policy: &GatePolicy, local_fs: bool) -> LiveMiss {
    match error {
        VolumeError::NotFound(_) => LiveMiss::NotFound,
        VolumeError::NotADirectory(_) => LiveMiss::NotAFolder,
        VolumeError::NestedArchive(_) => LiveMiss::NestedArchive,
        VolumeError::MissingArchivePart(part) => LiveMiss::MissingArchivePart { part: part.clone() },
        VolumeError::PermissionDenied { .. }
            if local_fs && path.is_some_and(|path| (policy.denial_is_privacy)(path)) =>
        {
            LiveMiss::NeedsDiskAccess(PrivacyGate::Refused)
        }
        VolumeError::PermissionDenied { .. } => LiveMiss::PermissionDenied,
        VolumeError::Cancelled(_) => LiveMiss::Cancelled,
        // Every other failure (a dropped session, a timeout, an I/O fault) is the
        // volume not answering, which is all the model can act on.
        _ => LiveMiss::Unreachable(Stall::Failed),
    }
}

// ── The bounded run ───────────────────────────────────────────────────────────

/// Volumes with a live read in flight. A read leaves only when its task really
/// returns, so a hung mount holds its slot and the next call answers `Busy`
/// instead of parking another thread behind it.
static IN_FLIGHT: LazyLock<Mutex<HashSet<String>>> = LazyLock::new(Mutex::default);

/// A claimed slot in [`IN_FLIGHT`], freed on drop.
struct Slot(String);

impl Slot {
    fn claim(volume_id: &str) -> Option<Self> {
        // The lock is released before a `Slot` exists: its drop takes the lock too.
        let claimed = IN_FLIGHT.lock_ignore_poison().insert(volume_id.to_string());
        claimed.then(|| Self(volume_id.to_string()))
    }
}

impl Drop for Slot {
    fn drop(&mut self) {
        IN_FLIGHT.lock_ignore_poison().remove(&self.0);
    }
}

/// Run `read` for `volume_id` under `cfg`, one at a time per volume, raced
/// against `turn_cancel`.
///
/// The read gets its own token: the deadline flips it (a backend that lists in
/// round trips, SMB or MTP, stops between them), then waits the grace, then
/// abandons the task. So does the turn's cancel, which answers `Cancelled` at
/// once. Dropping this future (an AI client hanging up) flips it too. The read
/// runs on the app's shared runtime, not the caller's: a turn's runtime is
/// single-threaded and ends with the turn, and an abandoned read must still
/// finish to free its slot.
pub(crate) async fn run_bounded<T, F>(
    volume_id: &str,
    cfg: LiveReadConfig,
    turn_cancel: &CancellationToken,
    read: impl FnOnce(CancellationToken) -> F,
) -> Result<T, LiveMiss>
where
    T: Send + 'static,
    F: Future<Output = Result<T, LiveMiss>> + Send + 'static,
{
    if turn_cancel.is_cancelled() {
        return Err(LiveMiss::Cancelled);
    }
    let Some(slot) = Slot::claim(volume_id) else {
        return Err(LiveMiss::Unreachable(Stall::Busy));
    };
    let stop = CancellationToken::new();
    let _stop_on_drop = stop.clone().drop_guard();
    let reading = read(stop.clone());
    let mut task = tauri::async_runtime::spawn(async move {
        let _slot = slot;
        reading.await
    });

    let cooperative_until = Instant::now() + cfg.timeout.saturating_sub(cfg.cancel_grace);
    tokio::select! {
        done = &mut task => return finished(done, false),
        () = turn_cancel.cancelled() => return Err(LiveMiss::Cancelled),
        () = sleep_until(cooperative_until) => {}
    }
    // Past the window: ask the read to stop, and give it the grace to answer.
    stop.cancel();
    tokio::select! {
        done = &mut task => finished(done, true),
        () = turn_cancel.cancelled() => Err(LiveMiss::Cancelled),
        // Dropping `task` detaches it: abandoned, not stopped.
        () = sleep_until(Instant::now() + cfg.cancel_grace) => Err(LiveMiss::Unreachable(Stall::Deadline)),
    }
}

/// A finished read's answer. `stopped_by_deadline` turns the read's own
/// `Cancelled` (the deadline asked it to stop) into the stall it really is.
fn finished<T>(done: Result<Result<T, LiveMiss>, tauri::Error>, stopped_by_deadline: bool) -> Result<T, LiveMiss> {
    match done {
        Ok(Err(LiveMiss::Cancelled)) if stopped_by_deadline => Err(LiveMiss::Unreachable(Stall::Deadline)),
        Ok(answer) => answer,
        Err(e) => {
            log::warn!(target: "agent::tools::listing", "list_dir: a live read panicked: {e}");
            Err(LiveMiss::Unreachable(Stall::Failed))
        }
    }
}

// ── The production read ───────────────────────────────────────────────────────

/// The pane's archive-aware resolve (`VolumeManager::resolve_to_list`) for a
/// volume id and a path, injected so a test routes through a registry of its own.
pub(crate) type LiveRoute =
    Arc<dyn Fn(String, AppPathBuf) -> Pin<Box<dyn Future<Output = ResolvedVolume> + Send>> + Send + Sync>;

/// The app's own registry, the one a pane's listing resolves through.
pub(crate) fn pane_route() -> LiveRoute {
    Arc::new(|volume_id, path| {
        Box::pin(async move {
            crate::file_system::volume::manager::get_volume_manager()
                .resolve_to_list(&volume_id, &path)
                .await
        })
    })
}

/// What a live read found: the entries, and whether an archive served them.
pub(crate) struct LiveRows {
    pub entries: Vec<FileEntry>,
    pub from_archive: bool,
}

/// Gate `target` (when the volume's paths are `std::fs` paths), then list it
/// through the provider the way a pane opens a folder. `stop` reaches the
/// listing; the gate is a few `lstat`s, abandoned with the read if one hangs.
///
/// A path crossing into an archive (`release.zip/docs`) gates the ARCHIVE's own
/// path on this volume first, because the resolve then stats and sniffs it, and
/// lists through the `ArchiveVolume` the pane's resolve swaps in. A name that only
/// looks like an archive (a folder `foo.zip`) resolves as a plain path and is
/// gated and listed whole, as any folder.
pub(crate) async fn read_live(
    volume: Arc<dyn Volume>,
    volume_id: String,
    target: LiveTarget,
    policy: GatePolicy,
    route: LiveRoute,
    stop: CancellationToken,
) -> Result<LiveRows, LiveMiss> {
    let local_fs = volume.supports_local_fs_access();
    let asked = crate::commands::wire_path::read_on_volume(&target.path).ok();
    if let Some((archive, inner)) = asked.as_deref().and_then(archive_boundary_candidate_at) {
        let gated = gate(&target, archive.as_str(), local_fs, policy).await?;
        if stop.is_cancelled() {
            return Err(LiveMiss::Cancelled);
        }
        // The archive as the gate placed it (its links resolved), the inner path under it.
        let path = crate::commands::wire_path::read_on_volume(&gated)
            .ok()
            .and_then(|archive| archive.join_relative(&inner).ok())
            .ok_or(LiveMiss::NotFound)?;
        let resolved = route(volume_id, path.clone()).await;
        if resolved.routed.is_some_and(RoutedKind::is_archive) {
            let archive_volume = resolved.volume.ok_or(LiveMiss::Unreachable(Stall::Failed))?;
            let entries = list_folder(archive_volume.as_ref(), &path, policy, &stop).await?;
            return Ok(LiveRows {
                entries,
                from_archive: true,
            });
        }
        // The archive's parent failed or outran the resolve's deadline: whether this is
        // an archive is unknown, so reading it as a plain folder would answer a guess.
        if resolved.unconfirmed.is_some_and(RoutedKind::is_archive) {
            return Err(LiveMiss::Unreachable(Stall::Failed));
        }
    }
    let path = gate(&target, &target.path, local_fs, policy).await?;
    if stop.is_cancelled() {
        return Err(LiveMiss::Cancelled);
    }
    // The folder as the volume takes it, read typed; text that names no place is
    // no folder to list.
    let Ok(folder) = crate::commands::wire_path::read_on_volume(&path) else {
        return Err(LiveMiss::NotFound);
    };
    let entries = list_folder(volume.as_ref(), &folder, policy, &stop).await?;
    Ok(LiveRows {
        entries,
        from_archive: false,
    })
}

/// List `folder` on `volume`, the pane's open, its failure as a typed miss.
async fn list_folder(
    volume: &dyn Volume,
    folder: &AppPath,
    policy: GatePolicy,
    stop: &CancellationToken,
) -> Result<Vec<FileEntry>, LiveMiss> {
    let local_fs = volume.supports_local_fs_access();
    let error = match cmdr_listing::entries_as_stored(volume, folder, Some(stop)).await {
        Ok(entries) => return Ok(entries),
        Err(error) => error,
    };
    if names_a_file(volume, folder, &error).await {
        return Err(LiveMiss::NotAFolder);
    }
    // A privacy question is the OS's, asked of a local folder's native path only.
    let native = local_fs.then(|| folder.to_native().ok()).flatten();
    if !(local_fs && matches!(error, VolumeError::PermissionDenied { .. })) {
        return Err(volume_miss(&error, native.as_deref(), &policy, local_fs));
    }
    // Telling a privacy refusal from the folder's own permissions reads the
    // gate's anchor: a blocking call.
    let miss = tauri::async_runtime::spawn_blocking(move || volume_miss(&error, native.as_deref(), &policy, true))
        .await
        .unwrap_or(LiveMiss::Unreachable(Stall::Failed));
    Err(miss)
}

/// Whether a listing that failed with `error` failed because `folder` is a file.
/// Each backend words that its own way (macOS answers `ENOTDIR`, Windows' local
/// listing a path that isn't there), so a vague answer asks the volume what is
/// there: one stat, paid only by a failed read. A file read as a folder answered
/// `unreachable` and sent the model off to say the boot disk had disconnected.
async fn names_a_file(volume: &dyn Volume, folder: &AppPath, error: &VolumeError) -> bool {
    if !matches!(error, VolumeError::NotFound(_) | VolumeError::IoError { .. }) {
        return false;
    }
    volume.get_metadata(folder).await.is_ok_and(|entry| !entry.is_directory)
}

// ── The answer ────────────────────────────────────────────────────────────────

/// Everything a live read needs, resolved by the caller so the tests can inject
/// the volume, the budgets, and the privacy rules.
pub(crate) struct LiveAsk<'a> {
    pub resolved: &'a ResolvedLocation,
    pub facts: &'a VolumeFacts,
    pub opts: &'a ListOptions,
    pub view: &'a VolumeView,
    /// The registered volume, `None` when it left between the resolve and now.
    pub volume: Option<Arc<dyn Volume>>,
    /// The pane's archive-aware resolve, for a path that crosses into an archive.
    pub route: LiveRoute,
    pub cancel: &'a CancellationToken,
    pub cfg: LiveReadConfig,
    pub policy: GatePolicy,
}

/// Answer from one bounded live read of the resolved folder.
pub(crate) async fn answer_live(ask: LiveAsk<'_>) -> ToolResult {
    let location = &ask.resolved.location;
    // The cap stops what's kept, so a page past it would be a page of nothing.
    if ask.opts.offset >= LIVE_ENTRY_CAP {
        return Err(ToolError::invalid_params(format!(
            "This folder is read live, which keeps its first {} entries, so offset {} is past them. List a subfolder, or search it with a name pattern.",
            format_number(LIVE_ENTRY_CAP as u64),
            ask.opts.offset
        )));
    }
    let reconnects = reconnects(ask.facts, &location.volume_id);
    let Some(volume) = ask.volume else {
        return to_value(&LiveMiss::Unreachable(Stall::Failed).into_result(location, &ask.resolved.name, reconnects));
    };
    let target = LiveTarget {
        root: ask.resolved.root.clone(),
        path: location.path.clone(),
        others: ask
            .facts
            .volumes
            .iter()
            .filter(|v| v.live && v.id != location.volume_id)
            .map(|v| OtherVolume {
                volume_id: v.id.clone(),
                name: v.name.clone(),
                root: v.root.clone(),
            })
            .collect(),
        skips: {
            let volume_id = location.volume_id.clone();
            Arc::new(move |path: &str| index().scan_skips(&volume_id, path))
        },
    };
    let policy = ask.policy;
    let (route, volume_id) = (ask.route, location.volume_id.clone());
    let read = move |stop| read_live(volume, volume_id, target, policy, route, stop);
    match run_bounded(&location.volume_id, ask.cfg, ask.cancel, read).await {
        Ok(rows) => to_value(&build_live_list_dir(
            location,
            rows.entries,
            ask.view,
            ask.opts,
            rows.from_archive,
        )),
        Err(miss) => to_value(&miss.into_result(location, &ask.resolved.name, reconnects)),
    }
}

/// Whether `volume_id` is a session Cmdr owns, which the frontend's backoff loop brings back
/// after a drop and `connect_volume` can wait out. An OS mount or a local disk isn't: Cmdr has
/// nothing of its own to reconnect there.
fn reconnects(facts: &VolumeFacts, volume_id: &str) -> bool {
    use cmdr_fs::volume::ConnectionState;
    facts.get(volume_id).is_some_and(|v| {
        matches!(
            v.connection_state,
            Some(ConnectionState::Direct | ConnectionState::Disconnected)
        )
    })
}

/// The coverage block for a live read. A complete read is authoritative about
/// what's in the folder right now; one the entry cap cut isn't. The index's own
/// token rides along, so `off` still says the volume has no index. A read inside
/// an archive says so: no drive index looks inside one.
pub(crate) fn live_coverage(enabled: bool, freshness: Option<Freshness>, capped: bool, from_archive: bool) -> Coverage {
    let note = match (from_archive, capped) {
        (false, true) => format!(
            "Read live just now, and cut at the first {} entries, so the total is a lower bound. Folder sizes need the drive index, so they're absent.",
            format_number(LIVE_ENTRY_CAP as u64)
        ),
        (false, false) => "Read live just now, because the drive index doesn't list this folder. Folder sizes need the index, so they're absent.".to_string(),
        (true, true) => format!(
            "Read just now from inside an archive, and cut at the first {} entries, so the total is a lower bound. The drive index doesn't look inside archives, so folder sizes are absent.",
            format_number(LIVE_ENTRY_CAP as u64)
        ),
        (true, false) => "Read just now from inside an archive. The drive index doesn't look inside archives, so folder sizes are absent.".to_string(),
    };
    Coverage {
        source: if from_archive {
            ListSource::Archive
        } else {
            ListSource::Live
        },
        index_status: status_token(enabled, freshness).to_string(),
        authoritative: !capped,
        as_of: None,
        note: Some(note),
    }
}

/// Shape a live read's entries. Pure, so the cap and the unknown folder sizes are
/// testable without a volume.
///
/// The cap keeps the FIRST [`LIVE_ENTRY_CAP`] entries in the provider's own order
/// (folders first, then names), so a capped folder pages over a stable set; the
/// requested order applies within it.
pub(crate) fn build_live_list_dir(
    location: &Location,
    mut entries: Vec<FileEntry>,
    volume: &VolumeView,
    opts: &ListOptions,
    from_archive: bool,
) -> ListDirResult {
    let capped = entries.len() > LIVE_ENTRY_CAP;
    entries.truncate(LIVE_ENTRY_CAP);
    let children: Vec<ChildEntry> = entries.into_iter().map(child_from_entry).collect();
    let page = sort_and_page(children, opts);
    let total = page.total;
    let fitted = crate::tools::fit_to_result_budget(page.rows);
    let returned = fitted.items.len();
    ListDirResult {
        location: location.clone(),
        coverage: live_coverage(volume.enabled, volume.freshness, capped, from_archive),
        volume: volume.block.clone(),
        // A live read has no recursive total to state: absent, never a zero.
        size: None,
        total: Some(total),
        total_is_lower_bound: capped,
        returned: Some(returned),
        offset: opts.offset,
        truncated: capped || opts.offset.saturating_add(returned) < total,
        remainder: None,
        sorted_by: opts.sort_by.token(),
        children: Some(fitted.items),
    }
}

/// Map a live listing's entry into the model-facing child shape. A file's size is
/// its own; a folder's is unknown, since a recursive total needs the index.
fn child_from_entry(entry: FileEntry) -> ChildEntry {
    let size = if entry.is_directory {
        SizeClaim::unknown()
    } else {
        SizeClaim::exact(entry.size)
    };
    ChildEntry::new(
        entry.name,
        RowKind::of(entry.is_directory, entry.is_symlink),
        size,
        entry.modified_at,
    )
}

#[cfg(test)]
#[path = "live_tests.rs"]
mod tests;
