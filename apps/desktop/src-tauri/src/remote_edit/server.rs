//! Reading a server's file: its look, its bytes into a file of ours, or its hash alone.
//!
//! What a session calls "the server file" is always one look and one read that belong together: the
//! look is taken before the bytes and again after, and a file that changed in between is read again.

use std::fs::File;
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use cmdr_fs::app_path::{AppPath, AppPathBuf, PathArithmetic as _};
use cmdr_fs::ignore_poison::IgnorePoison;
use cmdr_fs::log_error::LogError;
use cmdr_fs::log_private::LogPrivate;
use cmdr_fs::volume::host::same_place::{PlaceLook, PlaceNow, SamePlace as _};
use cmdr_fs::volume::{ConnectionState, MutationEvent, RealPath, Volume, VolumeError, VolumeId};
use cmdr_network::smb_same_share::AppSamePlace;
use cmdr_operations::OriginalLook;
use cmdr_remote_edit::{ContentHash, ContentHasher};
use tokio_util::sync::CancellationToken;

use super::LOG_TARGET;
use super::in_zip;
use super::outside::Outside;
use super::wire::RemoteEditNotOpened;
use crate::file_system::default_app::OpenPathError;

/// The biggest file that opens this way, as for "Open with" on a file inside an archive.
pub(crate) const BIGGEST_FILE: u64 = 2 * 1024 * 1024 * 1024;

/// How often a file that changes while it's read is read again.
const READS: u32 = 3;

/// How long a look may take before the server counts as away.
const LOOK_TIMEOUT: Duration = Duration::from_secs(20);

/// The end of a session, as its running reads learn of it. ❗ A read outlives its cancel by a chunk, so
/// a session's folder is removed behind [`Self::reached`]: a file made in there meanwhile would keep it.
#[derive(Clone, Default)]
pub(crate) struct SessionEnd {
    over: CancellationToken,
    making_a_file: Arc<Mutex<()>>,
}

impl SessionEnd {
    pub(crate) fn token(&self) -> &CancellationToken {
        &self.over
    }

    /// Cancels every read. Once this returns, none of them makes a file any more. Blocks for as long as it
    /// takes to make one.
    pub(crate) fn reached(&self) {
        self.over.cancel();
        drop(self.making_a_file.lock_ignore_poison());
    }

    /// A new private file at `path`, unless the session is over.
    pub(super) fn new_file(&self, path: &Path) -> std::io::Result<File> {
        let _making_a_file = self.making_a_file.lock_ignore_poison();
        if self.over.is_cancelled() {
            return Err(std::io::ErrorKind::Interrupted.into());
        }
        let _ = cmdr_fs::disk::remove_file(path); // an earlier try's
        cmdr_fs::private_file::create_new(path)
    }
}

/// Where a session's file is: on a drive or a server, or inside a zip there.
#[derive(Clone)]
pub(crate) struct ServerPlace {
    pub(crate) outside: Arc<dyn Outside>,
    pub(crate) volume_id: VolumeId,
    pub(crate) path: AppPathBuf,
    /// The volume the id names.
    pub(crate) drive: Arc<dyn Volume>,
    /// What it led to when this file was last read or written, where it told.
    pub(crate) known: Option<PlaceLook>,
}

impl ServerPlace {
    /// Where the drive leads now. Another place answering under its id is a server that's away: ❌
    /// nothing it says of a file there is about ours.
    pub(crate) async fn is_still_there(&self) -> Result<Option<PlaceLook>, RemoteEditNotOpened> {
        match self.drive.place_now(self.known.as_ref()).await {
            Ok(PlaceNow::Same(place)) => Ok(Some(place)),
            Ok(PlaceNow::NotTold) if self.known.is_none() => Ok(None),
            Ok(PlaceNow::Another(_) | PlaceNow::NotTold) => Err(RemoteEditNotOpened::ServerAway),
            Err(e) if self.known.is_none() => Err(why_not(&e)),
            Err(_) => Err(RemoteEditNotOpened::ServerAway),
        }
    }

    /// Whether the volume knows that it's away, so its return is an arrival
    /// (`VolumeManager::on_volume_arrival`). One that reads as live, or has no connection to speak of,
    /// never says that it's back.
    pub(crate) fn says_when_its_back(&self) -> bool {
        match self.drive.connection_state() {
            None | Some(ConnectionState::Direct | ConnectionState::OsMount) => false,
            Some(
                ConnectionState::Disconnected
                | ConnectionState::NeedsSignIn
                | ConnectionState::NeedsHostKeyApproval
                | ConnectionState::SwitchedOff
                | ConnectionState::Saved,
            ) => true,
        }
    }

    /// The volume that serves the path. Asked afresh each time: a zip's is dropped and made again as
    /// others are browsed.
    async fn volume(&self) -> Result<Arc<dyn Volume>, RemoteEditNotOpened> {
        if !in_zip::is_inside_an_archive(&self.path) {
            return Ok(Arc::clone(&self.drive));
        }
        let resolved = self.outside.resolve(&self.volume_id, &self.path).await;
        if resolved.unconfirmed.is_some() {
            return Err(RemoteEditNotOpened::ServerAway);
        }
        // Without the zip, the drive's own answer is that there's no such file.
        Ok(resolved.volume.unwrap_or_else(|| Arc::clone(&self.drive)))
    }

    /// Has the panes read the file's row again when it isn't the one a session knew: nothing watches most
    /// servers, so a pane would go on showing its old size and date. In a zip, that's the zip's row.
    /// Beside whoever asks, since it's a round trip that nothing waits for.
    pub(crate) fn tell_panes_if_new(&self, now: OriginalLook, known: Option<OriginalLook>) {
        if known == Some(now) {
            return;
        }
        let shown = in_zip::archive_of(&self.path).unwrap_or_else(|| self.path.clone());
        let (drive, volume_id) = (Arc::clone(&self.drive), self.volume_id.clone());
        tauri::async_runtime::spawn(async move {
            if let (Some(folder), Some(name)) = (shown.parent(), shown.file_name()) {
                let changed = MutationEvent::Modified(name.wire().into_owned());
                drive.notify_mutation(&volume_id, folder, changed).await;
            }
        });
    }

    /// Whether the zip it's in shows every save made to it (`OriginalLook::tells_every_save`): a save
    /// swaps the whole zip, guarded by the zip's own look. Yes for a file in no zip, and where nobody
    /// could say, which the look that follows meets too.
    async fn zip_tells_every_save(&self) -> bool {
        let Some(zip) = in_zip::archive_of(&self.path).filter(|_| !self.drive.supports_local_fs_access()) else {
            return true;
        };
        let zip = self.drive.fresh_metadata(&zip).await;
        zip.map_or(true, |zip| OriginalLook::of(&zip).tells_every_save())
    }
}

/// Whether two looks are of one place: over one unbroken connection, or as the volume judges it
/// ([`Volume::place_now`]).
pub(crate) fn is_one_place(was: &PlaceLook, now: &PlaceLook) -> bool {
    let over_one_connection = was.over.is_some() && was.over == now.over;
    over_one_connection || AppSamePlace.is_the_same(was, now)
}

/// The server's file, as one fresh look found it.
#[derive(Debug, Clone)]
pub(crate) struct ServerNow {
    pub(crate) look: OriginalLook,
    pub(crate) bytes: u64,
    /// What to know the place by, for [`ServerPlace::known`].
    pub(crate) place: Option<PlaceLook>,
}

/// What a whole read of the server's file found.
#[derive(Debug, Clone)]
pub(crate) struct ServerRead {
    pub(crate) look: OriginalLook,
    pub(crate) hash: ContentHash,
    /// [`ServerNow::place`].
    pub(crate) place: Option<PlaceLook>,
}

/// Why it wasn't read. `None` for one the person canceled.
pub(crate) type NotRead = Option<RemoteEditNotOpened>;

/// Told how far a download has got: bytes so far, and in all when the server said.
pub(crate) type OnBytes = Arc<dyn Fn(u64, Option<u64>) + Send + Sync>;

/// The file at `path` now, links followed: what the write engine compares before a save.
pub(crate) async fn look(place: &ServerPlace) -> Result<ServerNow, RemoteEditNotOpened> {
    let place = place.clone();
    // Detached at its deadline: the volume finishes its round trip, and nobody waits for it.
    let asked = tauri::async_runtime::spawn(async move {
        let found = look_at_the_file(&place).await;
        if matches!(found, Err(RemoteEditNotOpened::ServerAway)) {
            return found;
        }
        // ❗ Behind the look, and whatever it found: a file that's gone or changed over there may be
        // another place's.
        let place = place.is_still_there().await?;
        found.map(|now| ServerNow { place, ..now })
    });
    match tokio::time::timeout(LOOK_TIMEOUT, asked).await {
        Ok(Ok(answer)) => answer,
        Ok(Err(_)) => Err(RemoteEditNotOpened::Unreadable),
        Err(_) => Err(RemoteEditNotOpened::ServerAway),
    }
}

async fn look_at_the_file(place: &ServerPlace) -> Result<ServerNow, RemoteEditNotOpened> {
    let volume = place.volume().await?;
    let at = real_path(&volume, &place.path).await?;
    let (look, entry) = OriginalLook::at(&*volume, &at).await.map_err(|e| why_not(&e))?;
    if entry.is_directory {
        return Err(RemoteEditNotOpened::NotAFile);
    }
    if volume.routes_over_a_parent() {
        // A link in a zip leads nowhere an app could follow.
        if entry.is_symlink {
            return Err(RemoteEditNotOpened::NotAFile);
        }
        if !look.has_checksum() {
            return Err(RemoteEditNotOpened::PasswordProtected);
        }
    }
    Ok(ServerNow {
        look,
        bytes: entry.size.unwrap_or(0),
        place: None,
    })
}

/// The file's permission bits, for a copy of it once it can't say any more. No answer is no reason
/// not to open it: such a copy is then private.
async fn mode_of(place: &ServerPlace) -> Option<u32> {
    let place = place.clone();
    let asked = tauri::async_runtime::spawn(async move {
        let volume = place.volume().await.ok()?;
        let at = real_path(&volume, &place.path).await.ok()?;
        volume.read_attributes(&at).await.ok()?.mode
    });
    tokio::time::timeout(LOOK_TIMEOUT, asked).await.ok()?.ok()?
}

/// Who's there, for a session that waits for its server.
pub(crate) enum Answers {
    /// Its server, whatever that says of the file.
    Ours,
    Nobody,
    /// The volume is up, and leads somewhere else than it did, or nobody can prove otherwise. With
    /// what's there, where it says.
    AnotherPlace(Option<PlaceLook>),
}

pub(crate) async fn who_answers(place: &ServerPlace) -> Answers {
    if !matches!(look(place).await, Err(RemoteEditNotOpened::ServerAway)) {
        return Answers::Ours;
    }
    let place = place.clone();
    // Detached like `look`, which it's no longer than.
    let asked = tauri::async_runtime::spawn(async move {
        let leads_to = place.drive.place_now(place.known.as_ref()).await;
        match leads_to {
            Ok(PlaceNow::Another(now)) => Answers::AnotherPlace(now),
            Ok(PlaceNow::NotTold) if place.known.is_some() => Answers::AnotherPlace(None),
            Ok(PlaceNow::NotTold | PlaceNow::Same(_)) | Err(_) => Answers::Nobody,
        }
    });
    match tokio::time::timeout(LOOK_TIMEOUT, asked).await {
        Ok(Ok(answer)) => answer,
        _ => Answers::Nobody,
    }
}

async fn real_path(volume: &Arc<dyn Volume>, path: &AppPath) -> Result<AppPathBuf, RemoteEditNotOpened> {
    match volume.resolved_path(path).await {
        RealPath::At(real) => Ok(real),
        RealPath::NotThere => Err(RemoteEditNotOpened::Gone),
        RealPath::CantSay => Ok(path.to_owned()),
    }
}

/// Reads the whole file, into a new private file at `into` or for its hash alone.
pub(crate) async fn read(
    place: &ServerPlace,
    into: Option<&Path>,
    end: &SessionEnd,
    on_bytes: OnBytes,
) -> Result<ServerRead, NotRead> {
    // What any place without working copies answers.
    let cant_edit = || {
        let error = OpenPathError::NotOnThisMac;
        Err(Some(RemoteEditNotOpened::App { error }))
    };
    if into.is_some() && !place.zip_tells_every_save().await {
        return cant_edit();
    }
    let mut place = place.clone();
    for _ in 0..READS {
        let before = look(&place).await?;
        // The one it's read from is the one that's looked at behind the read.
        place.known.clone_from(&before.place);
        if before.bytes > BIGGEST_FILE {
            return Err(Some(RemoteEditNotOpened::TooLarge {
                size: before.bytes,
                limit: BIGGEST_FILE,
            }));
        }
        if into.is_some() && !before.look.tells_every_save() {
            return cant_edit();
        }
        if into.is_some_and(|into| !has_room(into, before.bytes)) {
            return Err(Some(RemoteEditNotOpened::NoLocalRoom));
        }
        // ❗ A task of its own, which a cancel leaves to stop at its next chunk: ❌ never drop a
        // read halfway, since a phone's session can't take that (`crates/cmdr-mtp/CLAUDE.md`).
        let reading = tauri::async_runtime::spawn(read_once(
            place.clone(),
            into.map(Path::to_owned),
            before.look.size(),
            Arc::clone(&on_bytes),
            end.clone(),
        ));
        let read = tokio::select! {
            biased;
            () = end.over.cancelled() => return Err(None),
            read = reading => read.unwrap_or(Err(RemoteEditNotOpened::Unreadable)),
        };
        let (hash, bytes) = match read {
            Ok(read) => read,
            Err(why) => {
                // Gone or unreadable in another place says nothing of ours.
                place.is_still_there().await?;
                return Err(Some(why));
            }
        };
        let after = look(&place).await?;
        // A cut-off stream that ended quietly gives itself away by its length.
        let is_whole = before.look.size().is_none_or(|size| size == bytes);
        if after.look == before.look && is_whole {
            let look = after.look.wearing(mode_of(&place).await);
            let place = after.place;
            return Ok(ServerRead { look, hash, place });
        }
        log::info!(target: LOG_TARGET, "{} changed while it was read; reading it again", LogPrivate::path(&*place.path.wire()));
    }
    Err(Some(RemoteEditNotOpened::Unreadable))
}

async fn read_once(
    place: ServerPlace,
    into: Option<PathBuf>,
    total: Option<u64>,
    on_bytes: OnBytes,
    end: SessionEnd,
) -> Result<(ContentHash, u64), RemoteEditNotOpened> {
    let mut file = match &into {
        Some(into) => match end.new_file(into) {
            Ok(file) => Some(file),
            Err(_) if end.over.is_cancelled() => return Err(RemoteEditNotOpened::Unreadable), // nobody listens
            Err(e) => return Err(local_trouble(&e)),
        },
        None => None,
    };
    let volume = place.volume().await?;
    on_bytes(0, total);
    let mut hasher = ContentHasher::new();
    let mut done: u64 = 0;
    let mut stream = volume.open_read_stream(&place.path).await.map_err(|e| why_not(&e))?;
    while let Some(chunk) = stream.next_chunk().await {
        if end.over.is_cancelled() {
            return Err(RemoteEditNotOpened::Unreadable); // nobody listens any more
        }
        let chunk = chunk.map_err(|e| why_not(&e))?;
        done += chunk.len() as u64;
        if done > BIGGEST_FILE {
            return Err(RemoteEditNotOpened::TooLarge {
                size: done,
                limit: BIGGEST_FILE,
            });
        }
        hasher.update(&chunk);
        if let Some(file) = &mut file {
            // A chunk at a time into the page cache; the volume's own streams write this way too.
            file.write_all(&chunk).map_err(|e| local_trouble(&e))?;
        }
        on_bytes(done, total);
    }
    if let Some(file) = file {
        // On disk before any record says it's there.
        let synced = tauri::async_runtime::spawn_blocking(move || file.sync_all()).await;
        match synced {
            Ok(Ok(())) => {}
            Ok(Err(e)) => return Err(local_trouble(&e)),
            Err(_) => return Err(RemoteEditNotOpened::Unreadable),
        }
    }
    Ok(hasher.finish())
}

/// No answer goes ahead: a full disk then stops the write.
fn has_room(at: &Path, needed: u64) -> bool {
    let Some(folder) = at.parent() else { return true };
    cmdr_local::space::get_space_info_for_path(folder)
        .ok()
        .and_then(|space| space.available_bytes())
        .is_none_or(|free| free >= needed)
}

pub(super) fn local_trouble(e: &std::io::Error) -> RemoteEditNotOpened {
    log::warn!(target: LOG_TARGET, "couldn't write a working copy: {:?}", e.kind());
    match e.kind() {
        std::io::ErrorKind::StorageFull | std::io::ErrorKind::QuotaExceeded => RemoteEditNotOpened::NoLocalRoom,
        _ => RemoteEditNotOpened::Unreadable,
    }
}

fn why_not(error: &VolumeError) -> RemoteEditNotOpened {
    if error.transport_fault().is_some() {
        return RemoteEditNotOpened::ServerAway;
    }
    match error {
        VolumeError::NotFound(_) => RemoteEditNotOpened::Gone,
        VolumeError::PermissionDenied { .. } => RemoteEditNotOpened::NoPermission,
        VolumeError::NotConnected(_) => RemoteEditNotOpened::ServerAway,
        other => {
            log::info!(target: LOG_TARGET, "couldn't read a server's file: {}", LogError(other));
            RemoteEditNotOpened::Unreadable
        }
    }
}
