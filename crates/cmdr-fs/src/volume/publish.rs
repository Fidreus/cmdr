//! What [`Volume::publish_whole`](super::Volume::publish_whole) and
//! [`Volume::write_giving_access`](super::Volume::write_giving_access) ask and answer.

use super::VolumeError;
use crate::app_path::AppPath;
use crate::entry::FileEntry;

/// What a file published in one step may land on.
#[derive(Clone, Copy)]
pub enum PublishOnto<'a> {
    /// A name nothing holds. The new file gets what any new one here does.
    FreeName {
        /// The file it's a copy of, in whose place it can't go. Where that isn't open to exactly who
        /// may open any new file, [`PublishedFile::unsure`] says so.
        beside: &'a AppPath,
    },
    /// The file there, only while this says yes to it, as a fresh
    /// [`Volume::get_metadata`](super::Volume::get_metadata) reads it. The new bytes keep what it
    /// wears.
    Only(&'a (dyn Fn(&FileEntry) -> bool + Send + Sync)),
}

/// A file published in one step.
#[derive(Debug, Clone)]
pub struct PublishedFile {
    /// The file as it landed.
    pub entry: FileEntry,
    /// What it may not have kept of the file it replaced.
    pub unsure: Unsure,
}

/// What a replaced file may have lost without the volume being able to tell. A typed "nobody
/// knows", ❌ never a stand-in for a known loss, which is refused before the write.
// DEFAULT-OK: nothing is unsure.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Unsure {
    /// Who may open it: the old file's access couldn't be read, or the new one's didn't read back
    /// the same.
    pub access: bool,
    /// Its tags: the server wouldn't say whether it had any.
    pub tags: bool,
}

impl Unsure {
    /// Whether there's anything to tell the person.
    pub fn any(self) -> bool {
        self.access || self.tags
    }
}

/// What a staged file got of the access of the file it takes the place of.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct GivenAccess {
    /// Nobody can tell whether it's the same: the old list couldn't be read, or what the server made
    /// of it can't be compared.
    pub unsure: bool,
    /// It belongs to somebody else than the other file.
    pub changed_hands: bool,
}

/// Why a file wasn't published.
#[derive(Debug, Clone)]
pub enum NotPublished {
    /// What's at the name isn't what [`PublishOnto`] allows: another version of the file, no file,
    /// or one on a name that was free. It was left alone.
    NotThatFile,
    /// The new file couldn't be given exactly the old one's access, so nothing was written.
    AccessWouldChange,
    /// The write failed. ❗ After a transport fault nobody knows whether it landed.
    Volume(VolumeError),
}

impl From<VolumeError> for NotPublished {
    fn from(error: VolumeError) -> Self {
        Self::Volume(error)
    }
}
