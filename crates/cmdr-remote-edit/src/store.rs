//! What each session keeps on disk, and what to do with the ones a last run left.
//!
//! ```text
//! <root>/<session id>/          0700
//!   record.json                 what the session knows, written temp + rename
//!   incoming                    a download, until it's whole
//!   copy/<the file's name>      the working copy the person's app has open
//!   outgoing/<ticket>           immutable snapshots, one per upload
//!   older/<n>/<the file's name> saves a crash left behind, which the copy moved past and the server
//!                               may not have
//! ```
//!
//! The copy has a folder of its own, so a server file called `record.json` can't meet the record, and
//! what an editor puts beside its file is told from ours. Every call blocks. Rationale and the crash
//! table: `DETAILS.md`.

use std::io;
use std::path::{Path, PathBuf};

use cmdr_fs::{dir_read, disk, os_junk_files, private_file};
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};

use crate::files::{hash_file, private_copy, remove_if_there};
use crate::ids::{ContentHash, Millis, SessionId, Ticket};
use crate::local_name::LocalName;
use crate::platform;
use crate::session::{CopyTrouble, Effect, EndAnswer, EndHow, ReadAnswer, Record, Refusal, ReloadAnswer, Session};

const RECORD: &str = "record.json";
const INCOMING: &str = "incoming";
const COPY: &str = "copy";
const OUTGOING: &str = "outgoing";
const OLDER: &str = "older";

/// The record format this build writes, and the newest it reads.
const VERSION: u32 = 1;

/// Moves a file or folder to the Trash, or says why it couldn't. The host's.
type Trash<'a> = &'a dyn Fn(&Path) -> io::Result<()>;

/// The folders of all sessions, under one the host gives. Holds no state, so a clone is the same store.
#[derive(Debug, Clone)]
pub struct SessionStore {
    root: PathBuf,
}

/// What a last run left of one session.
#[derive(Debug)]
pub enum Found<L> {
    /// A session to go on with: run the effects like any step's, watch its copy, and tell it
    /// [`Event::CopyTouched`](crate::Event::CopyTouched) once the watch is on, for a save in between. One
    /// with an unsent edit waits for the person ([`UnsentReason::KeptFromLastRun`](crate::UnsentReason));
    /// the others are dormant ([`Session::is_dormant`]), or already ending.
    Session {
        /// Its id.
        id: SessionId,
        /// The session.
        session: Session<L>,
        /// Its first effects.
        effects: Vec<Effect<L>>,
    },
    /// Files that may hold an edit, with nothing to say where they belong. Kept until the person
    /// decides ([`SessionStore::trash_orphan`]).
    Orphan {
        /// The session it was.
        id: SessionId,
        /// What may hold the edit, likeliest first: what to show in the file manager. Never empty.
        files: Vec<PathBuf>,
        /// Why there's no session.
        reason: OrphanReason,
    },
}

/// Why a folder can't be a session again.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OrphanReason {
    /// Its record is missing, broken, or from before the working copy was there. A broken one is set aside,
    /// never deleted.
    NoRecord,
    /// A newer Cmdr wrote the record. That one can go on with it, so nothing was touched.
    NewerVersion,
    /// The working copy is gone, but a snapshot of an unsent edit is there.
    CopyMissing,
    /// The working copy is empty, and a snapshot of an unsent edit isn't: what a power cut leaves of a save.
    /// Or the person emptied the file, so it's theirs to say.
    CopyEmptied,
    /// The working copy or the record is there and can't be read now. The next launch tries again.
    Unreadable,
}

#[derive(Serialize)]
struct RecordOut<'a, L> {
    version: u32,
    session: &'a Record<L>,
}

#[derive(Deserialize)]
#[serde(bound = "L: DeserializeOwned")]
struct RecordIn<L> {
    session: Record<L>,
}

/// Read first, on its own, so a newer format is told from a broken file.
#[derive(Deserialize)]
struct VersionIn {
    version: u32,
}

enum ReadRecord<L> {
    Good(Box<Record<L>>),
    Newer,
    Missing,
    Broken,
    Unreadable,
}

impl SessionStore {
    /// The store under `root`, made (0700) if it isn't there. Its parent has to exist.
    pub fn new(root: PathBuf) -> io::Result<Self> {
        platform::private_dir(&root)?;
        Ok(Self { root })
    }

    /// Where all of it is.
    pub fn root(&self) -> &Path {
        &self.root
    }

    /// How many sessions' folders are under `root`, whatever is in them. `Err` when nobody can tell. For
    /// who's about to remove `root` as a whole.
    pub fn folders_left(root: &Path) -> io::Result<usize> {
        // No session of its own here, so an OS's droppings are only that.
        let entries = match dir_read::read_dir(root) {
            Ok(entries) => entries,
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(0),
            Err(e) => return Err(e),
        };
        let mut left = 0;
        for entry in entries {
            let entry = entry?;
            let is_droppings = os_junk_files::is_os_junk_file_name(&entry.file_name()) && !entry.file_type()?.is_dir();
            left += usize::from(!is_droppings);
        }
        Ok(left)
    }

    fn dir(&self, id: &SessionId) -> PathBuf {
        self.root.join(id.as_str())
    }

    /// Makes a session's folders. Before its first [`Effect::SaveRecord`].
    pub fn create(&self, id: &SessionId) -> io::Result<()> {
        let dir = self.dir(id);
        platform::private_dir(&dir)?;
        platform::private_dir(&dir.join(COPY))?;
        platform::private_dir(&dir.join(OUTGOING))
    }

    /// Runs [`Effect::SaveRecord`]: temp + rename, on disk when it returns. Nothing for a session
    /// that's over.
    pub fn save<L: Serialize + Clone + PartialEq>(&self, id: &SessionId, session: &Session<L>) -> io::Result<()> {
        let Some(record) = session.to_record() else {
            return Ok(());
        };
        let text = serde_json::to_vec_pretty(&RecordOut {
            version: VERSION,
            session: &record,
        })?;
        private_file::write_atomically(&self.dir(id).join(RECORD), &text)
    }

    /// Where a download goes until it's whole. The host creates it privately
    /// (`cmdr_fs::private_file::create_new`), then calls [`Self::accept_download`] or
    /// [`Self::replace_copy`]. A leftover of an earlier try is removed.
    pub fn incoming(&self, id: &SessionId) -> io::Result<PathBuf> {
        let path = self.incoming_path(id);
        remove_if_there(&path)?;
        Ok(path)
    }

    /// Where the finished download is, for what the host does to it before it becomes the working copy.
    pub fn incoming_path(&self, id: &SessionId) -> PathBuf {
        self.dir(id).join(INCOMING)
    }

    /// The working copy's path: what the person's app opens and the watcher watches.
    pub fn copy_path(&self, id: &SessionId, name: &LocalName) -> PathBuf {
        self.dir(id).join(COPY).join(name.as_str())
    }

    /// The finished download becomes the working copy. Answers what it holds, and its size.
    pub fn accept_download(&self, id: &SessionId, name: &LocalName) -> io::Result<(ContentHash, u64)> {
        let incoming = self.dir(id).join(INCOMING);
        platform::make_private(&incoming)?;
        let read = hash_file(&incoming)?;
        disk::rename(&incoming, self.copy_path(id, name))?;
        Ok(read)
    }

    /// Runs [`Effect::ReadCopy`]. With `keep`, snapshots first and hashes the snapshot, so the hash is
    /// of what an upload will send, whatever an editor writes meanwhile.
    pub fn read_copy(&self, id: &SessionId, name: &LocalName, read: Ticket, keep: bool) -> ReadAnswer {
        let copy = self.copy_path(id, name);
        let holds = if keep {
            let snapshot = self.snapshot_path(id, read);
            let made = remove_if_there(&snapshot)
                .and_then(|()| private_copy(&copy, &snapshot))
                .and_then(|()| hash_file(&snapshot));
            if made.is_err() {
                let _ = disk::remove_file(&snapshot); // best effort: the launch clears what's left
            }
            made
        } else {
            hash_file(&copy)
        };
        match holds {
            Ok((hash, bytes)) => ReadAnswer::Holds { hash, bytes },
            Err(e) if e.kind() == io::ErrorKind::NotFound => ReadAnswer::Trouble(CopyTrouble::Missing),
            Err(e) if is_out_of_room(&e) => ReadAnswer::Trouble(CopyTrouble::NoLocalRoom),
            Err(_) => ReadAnswer::Trouble(CopyTrouble::Unreadable),
        }
    }

    /// The snapshot the read with this ticket made: what [`UploadSource::Snapshot`](crate::UploadSource)
    /// sends.
    pub fn snapshot_path(&self, id: &SessionId, read: Ticket) -> PathBuf {
        self.dir(id).join(OUTGOING).join(read.0.to_string())
    }

    /// Runs [`Effect::DropSnapshot`].
    pub fn drop_snapshot(&self, id: &SessionId, read: Ticket) -> io::Result<()> {
        remove_if_there(&self.snapshot_path(id, read))
    }

    /// Finishes [`Effect::ReloadCopy`]: what's in [`Self::incoming`] takes the working copy's place, and
    /// what was there goes to the Trash if it's `instead_of`. Answers what the copy holds now. On `Err` the
    /// copy is what it was, or, if the disk refused the very last step, in the Trash.
    pub fn replace_copy<L>(
        &self,
        id: &SessionId,
        name: &LocalName,
        instead_of: ContentHash,
        trash: Trash<'_>,
    ) -> Result<ContentHash, ReloadAnswer<L>> {
        let unreadable = || ReloadAnswer::NotReplaced(Refusal::Copy(CopyTrouble::Unreadable));
        let incoming = self.dir(id).join(INCOMING);
        let copy = self.copy_path(id, name);
        let (hash, _) = hash_file(&incoming).map_err(|_| unreadable())?;
        // Again if an editor saves between the Trash and the rename, which `AlreadyExists` tells: that save is
        // no longer what the choice was about.
        for _ in 0..8 {
            match hash_file(&copy) {
                Ok((held, _)) if held == hash => {
                    let _ = disk::remove_file(&incoming); // best effort: the next download clears it
                    return Ok(hash);
                }
                Err(e) if e.kind() == io::ErrorKind::NotFound => {}
                Ok((held, _)) if held != instead_of => return Err(ReloadAnswer::CopyDiffers { hash: held }),
                Ok(_) => trash(&copy).map_err(|_| ReloadAnswer::NotReplaced(Refusal::Trash))?,
                // It may hold anything.
                Err(_) => return Err(unreadable()),
            }
            match move_without_replacing(&incoming, &copy) {
                Ok(()) => return Ok(hash),
                Err(e) if e.kind() == io::ErrorKind::AlreadyExists => {}
                Err(_) => return Err(unreadable()),
            }
        }
        Err(unreadable())
    }

    /// Runs [`Effect::EndSession`]: checks the working copy one last time, then removes the folder.
    /// Files a person or an editor left beside the copy go to the Trash, never away, and so do the older
    /// saves a crash left.
    pub fn end(
        &self,
        id: &SessionId,
        name: &LocalName,
        saved: ContentHash,
        how: EndHow,
        trash: Trash<'_>,
    ) -> EndAnswer {
        let copy = self.copy_path(id, name);
        let read = hash_file(&copy);
        let held = read.as_ref().ok().map(|(hash, _)| *hash);
        let is_edit = match read {
            Ok((hash, _)) if hash == saved => false,
            Ok((hash, _)) if how == EndHow::OnlyIfSaved => return EndAnswer::CopyDiffers { hash },
            Ok((hash, _)) if matches!(how, EndHow::TrashEdit { edit: Some(edit) } if edit != hash) => {
                return EndAnswer::CopyDiffers { hash };
            }
            Ok(_) => true,
            Err(e) if e.kind() == io::ErrorKind::NotFound => false,
            Err(_) if how == EndHow::OnlyIfSaved => {
                return EndAnswer::NotEnded(Refusal::Copy(CopyTrouble::Unreadable));
            }
            Err(_) => true,
        };
        // A save that only a snapshot has is somebody's work too.
        if self.set_snapshots_aside(id, name, saved, held).is_err() {
            return EndAnswer::NotEnded(Refusal::Copy(CopyTrouble::Unreadable));
        }
        let others = files_in(&self.dir(id).join(COPY), Some(name));
        let (Ok(others), Ok(older)) = (others, self.older_files(id, Some(name))) else {
            return EndAnswer::NotEnded(Refusal::Copy(CopyTrouble::Unreadable));
        };
        // The edit by its own path, whatever a listing makes of its name.
        let edit = is_edit.then(|| copy.clone());
        let others = others.into_iter().filter(|path| *path != copy);
        for path in edit.into_iter().chain(others).chain(older) {
            if trash(&path).is_err() {
                return EndAnswer::NotEnded(Refusal::Trash);
            }
        }
        // Nothing in there is anyone's now. A folder that won't go is found and ended at the next launch.
        let _ = self.discard(id);
        EndAnswer::Ended
    }

    /// Runs [`Effect::DiscardFolder`], for a session whose copy nobody has seen. ❌ Never for one that
    /// was edited: that's [`Self::end`].
    pub fn discard(&self, id: &SessionId) -> io::Result<()> {
        let dir = self.dir(id);
        // The record goes last: a crash halfway leaves a session with a missing copy, which ends, and
        // no copy without a record, which would read as an orphan.
        for part in [OUTGOING, COPY] {
            let part = dir.join(part);
            if disk::exists(&part) {
                dir_read::remove_dir_all(&part)?;
            }
        }
        if disk::exists(&dir) {
            dir_read::remove_dir_all(&dir)
        } else {
            Ok(())
        }
    }

    /// Moves an orphan's files to the Trash, then removes its folder.
    pub fn trash_orphan(&self, id: &SessionId, trash: Trash<'_>) -> io::Result<()> {
        for path in self.precious_files(id, None)? {
            trash(&path)?;
        }
        self.discard(id)
    }

    /// Every session a last run left, each with what to do about it. Uploads nothing, and removes only
    /// what no edit can be in: empty folders, half a download, and snapshots the copy or the server has
    /// too. Once, at launch, before any new session.
    pub fn found_at_launch<L>(&self, now: Millis) -> io::Result<Vec<Found<L>>>
    where
        L: Clone + PartialEq + DeserializeOwned,
    {
        let mut found = Vec::new();
        for entry in dir_read::read_dir(&self.root)?.flatten() {
            let id = entry
                .file_name()
                .into_string()
                .ok()
                .and_then(|name| SessionId::try_from(name).ok());
            let is_dir = entry.file_type().is_ok_and(|kind| kind.is_dir());
            if let (Some(id), true) = (id, is_dir)
                && let Some(one) = self.find(id, now)
            {
                found.push(one);
            }
        }
        Ok(found)
    }

    fn find<L>(&self, id: SessionId, now: Millis) -> Option<Found<L>>
    where
        L: Clone + PartialEq + DeserializeOwned,
    {
        let reason = match self.read_record(&id) {
            ReadRecord::Good(record) => return self.resume(id, *record, now),
            ReadRecord::Newer => OrphanReason::NewerVersion,
            ReadRecord::Missing => OrphanReason::NoRecord,
            ReadRecord::Unreadable => OrphanReason::Unreadable,
            ReadRecord::Broken => {
                self.set_record_aside(&id);
                OrphanReason::NoRecord
            }
        };
        self.orphan(id, None, reason)
    }

    fn resume<L: Clone + PartialEq>(&self, id: SessionId, record: Record<L>, now: Millis) -> Option<Found<L>> {
        let copy = match &record {
            // ❗ With a copy in place, the record is older than the copy, and can't say that nobody edited it.
            Record::Opening(opening) => match files_in(&self.dir(&id).join(COPY), Some(&opening.local_name)) {
                Ok(files) if files.is_empty() => None,
                Ok(_) => return self.orphan(id, Some(&opening.local_name), OrphanReason::NoRecord),
                Err(_) => return self.orphan(id, Some(&opening.local_name), OrphanReason::Unreadable),
            },
            Record::Editing(kept) => match self.copy_at_launch(&id, &kept.local_name, kept.synced.hash) {
                Ok(copy) => copy,
                Err(reason) => return self.orphan(id, Some(&kept.local_name), reason),
            },
        };
        let (session, effects) = Session::restore(record, copy, now);
        Some(Found::Session { id, session, effects })
    }

    /// What the working copy holds, `None` if it's gone with nothing lost, or why only a person can say
    /// which file is the edit.
    fn copy_at_launch(
        &self,
        id: &SessionId,
        name: &LocalName,
        saved: ContentHash,
    ) -> Result<Option<ContentHash>, OrphanReason> {
        let copy = match hash_file(&self.copy_path(id, name)) {
            Ok(read) => Some(read),
            Err(e) if e.kind() == io::ErrorKind::NotFound => None,
            // There, but unreadable for now: no session can vouch for it, and nothing may remove it.
            Err(_) => return Err(OrphanReason::Unreadable),
        };
        // Tickets start over, so a snapshot left in place would be in a new one's way.
        let has_older = self
            .set_snapshots_aside(id, name, saved, copy.map(|(hash, _)| hash))
            .map_err(|_| OrphanReason::Unreadable)?;
        match copy {
            None if has_older => Err(OrphanReason::CopyMissing),
            Some((hash, 0)) if has_older && hash != saved => Err(OrphanReason::CopyEmptied),
            copy => Ok(copy.map(|(hash, _)| hash)),
        }
    }

    /// Moves the snapshots of saves that neither the copy nor the server certainly has to `older/`, under
    /// the file's own name, and removes the others. Answers whether an older save with something in it is
    /// there, from this launch or an earlier one.
    fn set_snapshots_aside(
        &self,
        id: &SessionId,
        name: &LocalName,
        saved: ContentHash,
        copy: Option<ContentHash>,
    ) -> io::Result<bool> {
        let mut older = Vec::new();
        for path in self.older_files(id, Some(name))? {
            older.push(hash_file(&path)?);
        }
        for snapshot in files_in(&self.dir(id).join(OUTGOING), Some(name))? {
            let (hash, bytes) = hash_file(&snapshot)?;
            let is_elsewhere = hash == saved || Some(hash) == copy || older.contains(&(hash, bytes));
            if is_elsewhere {
                disk::remove_file(&snapshot)?;
                continue;
            }
            let all = self.dir(id).join(OLDER);
            platform::private_dir(&all)?;
            let free = (1u32..)
                .map(|n| all.join(n.to_string()))
                .find(|dir| !disk::exists(dir.join(name.as_str())));
            let Some(dir) = free else { continue };
            platform::private_dir(&dir)?;
            disk::rename(&snapshot, dir.join(name.as_str()))?;
            older.push((hash, bytes));
        }
        Ok(older.iter().any(|(hash, bytes)| *bytes > 0 && *hash != saved))
    }

    /// [`files_in`] each folder of `older/`.
    fn older_files(&self, id: &SessionId, name: Option<&LocalName>) -> io::Result<Vec<PathBuf>> {
        let mut files = Vec::new();
        for path in files_in(&self.dir(id).join(OLDER), name)? {
            match disk::symlink_metadata(&path)?.is_dir() {
                true => files.extend(files_in(&path, name)?),
                false => files.push(path),
            }
        }
        Ok(files)
    }

    fn orphan<L>(&self, id: SessionId, name: Option<&LocalName>, reason: OrphanReason) -> Option<Found<L>> {
        match self.precious_files(&id, name) {
            Ok(files) if files.is_empty() => {
                if matches!(reason, OrphanReason::NoRecord) {
                    let _ = self.discard(&id); // best effort: the next launch tries again
                }
                None
            }
            Ok(files) => Some(Found::Orphan { id, files, reason }),
            // Can't even be listed: leave it for a launch that can.
            Err(_) => None,
        }
    }

    /// What in a folder may hold an edit. An empty file comes last: it's the least likely one.
    fn precious_files(&self, id: &SessionId, name: Option<&LocalName>) -> io::Result<Vec<PathBuf>> {
        let mut files = files_in(&self.dir(id).join(COPY), name)?;
        files.extend(self.older_files(id, name)?);
        files.extend(files_in(&self.dir(id).join(OUTGOING), name)?);
        files.sort_by_key(|path| disk::symlink_metadata(path).is_ok_and(|meta| meta.len() == 0));
        Ok(files)
    }

    fn read_record<L: DeserializeOwned>(&self, id: &SessionId) -> ReadRecord<L> {
        let text = match disk::read(self.dir(id).join(RECORD)) {
            Ok(text) => text,
            Err(e) if e.kind() == io::ErrorKind::NotFound => return ReadRecord::Missing,
            Err(_) => return ReadRecord::Unreadable,
        };
        match serde_json::from_slice::<VersionIn>(&text) {
            Ok(VersionIn { version }) if version > VERSION => return ReadRecord::Newer,
            Ok(_) => {}
            Err(_) => return ReadRecord::Broken,
        }
        match serde_json::from_slice::<RecordIn<L>>(&text) {
            Ok(RecordIn { session }) => ReadRecord::Good(Box::new(session)),
            Err(_) => ReadRecord::Broken,
        }
    }

    /// Renames an unreadable record out of the way, so it stays for a look and is reported once a launch.
    fn set_record_aside(&self, id: &SessionId) {
        let dir = self.dir(id);
        let aside = (1..=100)
            .map(|n| dir.join(format!("record.unreadable-{n}.json")))
            .find(|path| !disk::exists(path));
        if let Some(aside) = aside {
            let _ = disk::rename(dir.join(RECORD), aside); // best effort: it's as unreadable where it is
        }
    }
}

/// Moves `from` to `to` on one disk, and refuses with `AlreadyExists` if anything is at `to`.
fn move_without_replacing(from: &Path, to: &Path) -> io::Result<()> {
    platform::make_private(from)?;
    match std::fs::hard_link(from, to) {
        Ok(()) => {
            let _ = disk::remove_file(from); // a second name for the same file; the next download clears it
            Ok(())
        }
        Err(e) if e.kind() == io::ErrorKind::AlreadyExists => Err(e),
        // A disk without hard links (exFAT): check, then rename, with a gap of microseconds.
        Err(_) if disk::exists(to) => Err(io::Error::from(io::ErrorKind::AlreadyExists)),
        Err(_) => disk::rename(from, to),
    }
}

fn is_out_of_room(e: &io::Error) -> bool {
    matches!(e.kind(), io::ErrorKind::StorageFull | io::ErrorKind::QuotaExceeded)
}

/// Everything right inside `dir` but what the OS drops there by itself. Empty for a missing one. ❗ A
/// server's file can have such a name too (`._site.conf`), so `own`, the session's, is always in, and with no
/// record to say it (`None`), so is everything.
fn files_in(dir: &Path, own: Option<&LocalName>) -> io::Result<Vec<PathBuf>> {
    let entries = match dir_read::read_dir(dir) {
        Ok(entries) => entries,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(e) => return Err(e),
    };
    let mut files = Vec::new();
    for entry in entries {
        let entry = entry?;
        let name = entry.file_name();
        let is_droppings = own.is_some_and(|own| name != own.as_str()) && os_junk_files::is_os_junk_file_name(&name);
        if !is_droppings {
            files.push(entry.path());
        }
    }
    files.sort();
    Ok(files)
}

#[cfg(test)]
#[path = "store_test.rs"]
mod tests;
