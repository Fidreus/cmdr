//! What a save of an edited file asks of the double: a version on every stat, a write in one step
//! onto the very file it was made from, and an owner to give a file back to.

use std::ops::ControlFlow;
use std::sync::Mutex;

use super::device::ContentSink;
use super::{InMemoryContent, InMemoryEntry, InMemoryVolume, shown};
use crate::app_path::{AppPath, AppPathBuf};
use crate::entry::{FileEntry, VersionTag};
use crate::ignore_poison::{IgnorePoison, RwLockIgnorePoison};
use crate::metadata::{AttributeState, OwnerIds};
use crate::volume::{
    GivenAccess, NotPublished, PublishOnto, PublishedFile, StreamLength, StreamWriteProgress, Unsure, Volume,
    VolumeError, VolumeReadStream, WriteMode,
};

/// What [`InMemoryVolume::with_version_tags`] makes a file's version from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TaggedBy {
    /// The write that made it, kept across a rename.
    Write,
    /// That and the path, as some WebDAV servers make an ETag.
    WriteAndPath,
}

/// What an edited file's save meets on the double.
// DEFAULT-OK: the plain store, which names no versions and gives no file away.
#[derive(Default)]
pub(super) struct Edits {
    /// What a stat's `FileEntry::version` is made from ([`InMemoryVolume::with_version_tags`]).
    version_tags: Option<TaggedBy>,
    /// Whether a renamed file gets a new date ([`InMemoryVolume::with_renames_that_redate`]).
    redates_on_rename: bool,
    /// Whether [`Volume::write_owner`] works ([`InMemoryVolume::with_owner_writes`]).
    owner_writes: bool,
    /// What [`Volume::opens_by_working_copy`] answers ([`InMemoryVolume::with_working_copies`]).
    pub(super) opens_by_working_copy: bool,
    /// What a replaced file's access comes to ([`InMemoryVolume::with_access`]).
    pub(super) access: Option<SavedAccess>,
    /// What it comes to once the bytes are up ([`InMemoryVolume::with_access_changed_meanwhile`]).
    access_later: Option<SavedAccess>,
    /// Every temp [`Volume::write_giving_access`] made, with whose access it got.
    gave_access: Mutex<Vec<(AppPathBuf, AppPathBuf)>>,
}

impl Edits {
    /// `entry` was just renamed ([`InMemoryVolume::with_renames_that_redate`]).
    pub(super) fn date_renamed(&self, entry: &mut InMemoryEntry) {
        if self.redates_on_rename && !entry.metadata.is_directory {
            entry.metadata.modified_at = entry.metadata.modified_at.map(|date| date + 60);
        }
    }
}

/// What a save makes of who may open the file it replaces ([`Volume::publish_whole`], or
/// [`Volume::write_giving_access`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SavedAccess {
    /// The new file has the old one's.
    Kept,
    /// The store won't say what it was.
    Unsure,
    /// The new file can't have it, so the save is refused.
    WouldChange,
}

impl InMemoryVolume {
    /// Makes a stat name the file's version, as a server with ETags does.
    pub fn with_version_tags(mut self, by: TaggedBy) -> Self {
        self.edits.version_tags = Some(by);
        self
    }

    /// Sets what a save over a file meets of its access, as an object store with ACLs does, or a
    /// share, on a double that doesn't publish writes whole ([`Volume::has_access_lists`]).
    pub fn with_access(mut self, access: SavedAccess) -> Self {
        self.edits.access = Some(access);
        self
    }

    /// Makes [`Volume::renew_access`] answer this, as a share does once somebody changed who may open
    /// the old file while the new one uploaded. Without it, the answer is [`Self::with_access`]'s.
    pub fn with_access_changed_meanwhile(mut self, access: SavedAccess) -> Self {
        self.edits.access_later = Some(access);
        self
    }

    /// `entry`'s row as a stat of `path` answers it.
    pub(super) fn stated(&self, path: &AppPath, entry: &InMemoryEntry) -> FileEntry {
        let mut row = self.as_listed(entry.metadata.clone());
        let write = format!("{}.{}", entry.node, entry.saves);
        row.version = self.edits.version_tags.map(|by| match by {
            TaggedBy::Write => VersionTag::of(&[&write]),
            TaggedBy::WriteAndPath => VersionTag::of(&[&write, &path.wire()]),
        });
        row
    }

    /// Makes every rename of a file date it anew, as a server does that counts one as a change.
    pub fn with_renames_that_redate(mut self) -> Self {
        self.edits.redates_on_rename = true;
        self
    }

    /// Makes [`Volume::write_owner`] give a file away, as a server does for an account that may.
    pub fn with_owner_writes(mut self) -> Self {
        self.edits.owner_writes = true;
        self
    }

    pub(super) async fn write_owner_impl(
        &self,
        path: &AppPath,
        owner: OwnerIds,
    ) -> Result<AttributeState, VolumeError> {
        if !self.edits.owner_writes {
            return Err(VolumeError::NotSupported);
        }
        self.set_owner(path, owner);
        self.read_attributes(path).await
    }

    /// Whose access each temp got, in order ([`Volume::write_giving_access`]).
    pub fn gave_access(&self) -> Vec<(AppPathBuf, AppPathBuf)> {
        self.edits.gave_access.lock_ignore_poison().clone()
    }

    pub(super) async fn write_giving_access_impl(
        &self,
        temp: &AppPath,
        mode: WriteMode,
        access_of: &AppPath,
        length: StreamLength,
        stream: Box<dyn VolumeReadStream>,
        on_progress: &(dyn Fn(StreamWriteProgress) -> ControlFlow<()> + Sync),
    ) -> Result<GivenAccess, NotPublished> {
        let given = given(self.edits.access)?;
        self.write_from_stream(temp, mode, length, stream, on_progress).await?;
        let gave = (temp.to_owned(), access_of.to_owned());
        self.edits.gave_access.lock_ignore_poison().push(gave);
        Ok(given)
    }

    pub(super) fn renew_access_impl(&self) -> Result<GivenAccess, NotPublished> {
        given(self.edits.access_later.or(self.edits.access))
    }

    pub(super) async fn publish_whole_impl(
        &self,
        path: &AppPath,
        onto: PublishOnto<'_>,
        length: StreamLength,
        mut stream: Box<dyn VolumeReadStream>,
        on_progress: &(dyn Fn(StreamWriteProgress) -> ControlFlow<()> + Sync),
    ) -> Result<PublishedFile, NotPublished> {
        if !self.publishes_writes_whole {
            return Err(VolumeError::NotSupported.into());
        }
        let mut data = ContentSink::default();
        let mut written = 0u64;
        while let Some(chunk) = stream.next_chunk().await {
            let chunk = chunk?;
            written += chunk.len() as u64;
            self.check_room_for(written)?;
            data.push(&chunk);
            self.breathe().await;
            if on_progress(StreamWriteProgress::in_order(written, length)).is_break() {
                return Err(VolumeError::Cancelled("Operation cancelled".into()).into());
            }
        }
        self.publish_onto(path, onto, data.finish())
    }

    /// Publishes `data` onto what `onto` allows, judged and written under one lock. A replaced file
    /// keeps its mode and what else it wears.
    fn publish_onto(
        &self,
        path: &AppPath,
        onto: PublishOnto<'_>,
        data: InMemoryContent,
    ) -> Result<PublishedFile, NotPublished> {
        let normalized = self.normalize(path).into_owned();
        let mut entries = self.entries.write_ignore_poison();
        let replaced = match (onto, entries.get(&normalized)) {
            (PublishOnto::FreeName { .. }, None) => None,
            (PublishOnto::Only(is_still), Some(held)) if is_still(&self.stated(&normalized, held)) => {
                Some((held.metadata.permissions, held.extra.clone(), held.dos, held.owner))
            }
            _ => return Err(NotPublished::NotThatFile),
        };
        let access = match (&replaced, self.edits.access) {
            // Any new file's access, which isn't the old one's.
            (None, Some(SavedAccess::WouldChange)) => Some(SavedAccess::Unsure),
            (_, access) => access,
        };
        if access == Some(SavedAccess::WouldChange) {
            return Err(NotPublished::AccessWouldChange);
        }
        self.insert_file(&mut entries, normalized.clone(), data)?;
        let landed = entries
            .get_mut(&normalized)
            .ok_or_else(|| VolumeError::NotFound(shown(&normalized)))?;
        if let Some((permissions, extra, dos, owner)) = replaced {
            landed.metadata.permissions = permissions;
            landed.extra = extra;
            landed.dos = dos;
            landed.owner = owner;
        }
        Ok(PublishedFile {
            entry: self.stated(&normalized, landed),
            unsure: Unsure {
                access: access == Some(SavedAccess::Unsure),
                tags: false,
            },
        })
    }
}

fn given(access: Option<SavedAccess>) -> Result<GivenAccess, NotPublished> {
    match access.ok_or(VolumeError::NotSupported)? {
        SavedAccess::WouldChange => Err(NotPublished::AccessWouldChange),
        access => Ok(GivenAccess {
            unsure: access == SavedAccess::Unsure,
            changed_hands: false,
        }),
    }
}
