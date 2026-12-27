//! How a file on a server or phone looked when an edit read it
//! ([`OriginalLook`]), so the swap that replaces it can tell whether it's still
//! that file (`staged_write_landing.rs`, asked for by a remote zip edit and by a
//! save of an edited file, `../save_back.rs`).

use cmdr_archive::{ArchiveNode, ArchiveVolume};
use cmdr_fs::app_path::AppPath;
use cmdr_fs::entry::{FileEntry, ListedNode, VersionTag};
use cmdr_fs::volume::{Volume, VolumeError};
use serde::{Deserialize, Serialize};

use super::interrupted_landing::NameHeld;

/// One stat of a file, compared with a later one of the same path on the same
/// volume, so both report the same fields. Two looks are equal when the server
/// said the same of the file both times.
///
/// **What it can't tell apart** is what the server doesn't give: two saves of one size
/// within one second, where dates are whole seconds and neither nodes nor versions have a
/// name (SFTP, a WebDAV server without ETags). A
/// change of permissions or owner alone isn't in it either
/// (`../archive_edit/DETAILS.md` § "Another app saves the zip during an edit").
///
/// **A file inside a zip** is compared by its content alone: the size and the checksum the zip
/// records for it ([`Self::at`]). So a save of another file in that zip, by anyone and with any
/// tool, leaves this one the same, and so does a date some tool writes differently.
///
/// Serializable, for a caller that remembers a file across restarts. ❗ Keep every field's
/// name and meaning: a look written by an older version has to read back.
#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct OriginalLook {
    held: NameHeld,
    /// The server gave a size or a date.
    can_tell: bool,
    /// Which node it was, where the server numbers them: the volume's and the file's.
    #[serde(with = "listed_node", default)]
    node: Option<ListedNode>,
    /// The CRC-32 a zip records for the file, for one that's inside a zip.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    checksum: Option<u32>,
    /// Which version it was, where the server names them. Missing in a record from before looks
    /// carried one, which then compares as it did.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    version: Option<VersionTag>,
    /// The permission bits it had, where somebody asked ([`Self::wearing`]). ❌ No part of telling
    /// two versions apart.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    mode: Option<u32>,
    /// What it held, as its BLAKE3 hash, where somebody read it whole ([`Self::holding`]). ❌ No part of
    /// telling two versions apart, which a stat does, and not stored: who keeps a look keeps the hash.
    #[serde(skip)]
    holds: Option<[u8; 32]>,
}

impl PartialEq for OriginalLook {
    fn eq(&self, other: &Self) -> bool {
        match (self.checksum, other.checksum) {
            (Some(one), Some(another)) => one == another && self.size() == other.size(),
            (None, None) => {
                (self.held, self.can_tell, self.node, self.version)
                    == (other.held, other.can_tell, other.node, other.version)
            }
            (Some(_), None) | (None, Some(_)) => false,
        }
    }
}

impl Eq for OriginalLook {}

impl OriginalLook {
    /// The file as `entry`, a `Volume::fresh_metadata`, says it is. ❌ Never a listing's row,
    /// which some backends fill in differently.
    ///
    /// ❗ Its `inode` is left out: a phone's row carries an MTP object handle there, which another
    /// connection numbers anew, so a file nobody touched would read as changed after a replug.
    /// Every backend whose number lasts gives it as `node_id`.
    pub fn of(entry: &FileEntry) -> Self {
        Self {
            held: NameHeld::of(entry).without_inode(),
            can_tell: entry.size.is_some() || entry.modified_at.is_some(),
            node: entry.node_id,
            checksum: None,
            version: entry.version,
            mode: None,
            holds: None,
        }
    }

    /// The file at `path` on `volume`, the volume that SERVES the path (an archive's own, for a
    /// file inside one), with its row.
    ///
    /// # Errors
    ///
    /// The volume's own, `NotFound` included.
    pub async fn at(volume: &dyn Volume, path: &AppPath) -> Result<(Self, FileEntry), VolumeError> {
        let entry = volume.fresh_metadata(path).await?;
        let mut look = Self::of(&entry);
        if let Some(archive) = volume.as_any().downcast_ref::<ArchiveVolume>()
            && let Some(inner) = crate::archive_edit::inner_path_of(path)
        {
            look.checksum = archive.index().await?.zip_crc32(&inner);
        }
        Ok((look, entry))
    }

    /// Whether it's a file inside a zip whose content the zip vouches for with a checksum. Its zip
    /// takes no save of one without: it's encrypted, and a save would leave it open to read.
    pub fn has_checksum(&self) -> bool {
        self.checksum.is_some()
    }

    /// A file inside a zip, as the zip's directory lists it.
    pub(crate) fn of_zipped(node: &ArchiveNode, crc32: Option<u32>) -> Self {
        let held = NameHeld::of_zipped(node);
        Self {
            held,
            can_tell: true,
            node: None,
            checksum: crc32,
            version: None,
            mode: None,
            holds: None,
        }
    }

    /// Whether `row` can be this very file, for an undo that has only the row its planner read:
    /// a row holds no checksum. ❗ Not enough to replace anything by.
    pub(crate) fn may_be(&self, row: &FileEntry) -> bool {
        match self.checksum {
            Some(_) => self.held == NameHeld::of(row).without_inode(),
            None => self.is_still(row),
        }
    }

    /// Whether `now` is the same file, untouched, as far as the server says. A save changes a
    /// size or a date, so with neither there's nothing to go by, and the answer is no. ❌ Always
    /// no for a file inside a zip, whose row leaves out what counts: compare two looks.
    pub fn is_still(&self, now: &FileEntry) -> bool {
        self.is_still_but_for_its_version(now) && (self.version.is_none() || self.version == now.version)
    }

    /// The server says the same of `now` in all but the version it names. Two saves of one size
    /// within one second look like this, and so does a rename on a server whose ETags depend on the
    /// path: the bytes tell (`archive_edit/place_file.rs`'s `look_where_it_landed`).
    pub(crate) fn is_still_but_for_its_version(&self, now: &FileEntry) -> bool {
        self.can_tell
            && self.checksum.is_none()
            && self.held == NameHeld::of(now).without_inode()
            && self.node == now.node_id
    }

    /// The same file but for its date, and maybe its version, which many servers make from the date. A
    /// save of the same size looks like this, and so does a rename on a server that dates a file anew then.
    pub(crate) fn is_still_but_for_its_date(&self, now: &FileEntry) -> bool {
        let undated = |held: NameHeld| held.without_inode().undated();
        self.checksum.is_none()
            && self.size().is_some()
            && undated(self.held) == undated(NameHeld::of(now))
            && self.node == now.node_id
    }

    /// The server names the very version of `now` that it named here, whatever the date says.
    pub(crate) fn is_the_same_version(&self, now: &FileEntry) -> bool {
        self.version.is_some() && self.version == now.version
    }

    /// What it held, where somebody said so ([`Self::holding`]).
    pub(crate) fn held_bytes(&self) -> Option<[u8; 32]> {
        self.holds
    }

    /// Whether a save of the same size would show: its date gives one away, the version its server
    /// names, or a zip's checksum. ❌ Don't open a file for editing without: every later save would
    /// have to be asked about, or go over somebody else's. Some cameras date nothing they list.
    pub fn tells_every_save(&self) -> bool {
        self.held.modified_at().is_some() || self.version.is_some() || self.checksum.is_some()
    }

    /// The same look, knowing the permission bits the file has: what a copy of it gets once the file
    /// itself can't say any more ([`Operations::save_beside`](crate::Operations::save_beside)).
    pub fn wearing(self, mode: Option<u32>) -> Self {
        Self { mode, ..self }
    }

    /// The same look, knowing what the file held, as its BLAKE3 hash: what a landing goes by where a
    /// server dates a file anew as it's renamed, and nothing else tells it from somebody's save.
    pub fn holding(self, blake3: [u8; 32]) -> Self {
        Self {
            holds: Some(blake3),
            ..self
        }
    }

    pub(crate) fn mode(&self) -> Option<u32> {
        self.mode
    }

    /// The server named the version it was.
    pub(crate) fn names_a_version(&self) -> bool {
        self.version.is_some()
    }

    /// Its size in bytes, when the server gave one.
    pub fn size(&self) -> Option<u64> {
        self.held.size()
    }

    /// When it was last saved, in Unix seconds, when the server gave a date.
    pub fn modified_at(&self) -> Option<u64> {
        self.held.modified_at()
    }
}

/// How a look stores its node. One whose number doesn't fit is stored as none, and then the file
/// reads as changed, ❌ never as the same.
mod listed_node {
    use cmdr_fs::entry::ListedNode;
    use cmdr_fs::file_identity::FileId;
    use serde::{Deserialize, Deserializer, Serialize, Serializer};

    #[derive(Serialize, Deserialize)]
    #[serde(rename_all = "camelCase")]
    enum Stored {
        Whole { device: u64, node: u64 },
        InFolder { node: u64 },
    }

    pub(super) fn serialize<S: Serializer>(node: &Option<ListedNode>, to: S) -> Result<S::Ok, S::Error> {
        let stored = match *node {
            Some(ListedNode::Whole(id)) => id.node_u64().map(|node| Stored::Whole {
                device: id.device().raw(),
                node,
            }),
            Some(ListedNode::InFolder(node)) => Some(Stored::InFolder { node }),
            None => None,
        };
        stored.serialize(to)
    }

    pub(super) fn deserialize<'de, D: Deserializer<'de>>(from: D) -> Result<Option<ListedNode>, D::Error> {
        Ok(Option::<Stored>::deserialize(from)?.map(|stored| match stored {
            Stored::Whole { device, node } => ListedNode::Whole(FileId::from_stored(device, u128::from(node))),
            Stored::InFolder { node } => ListedNode::InFolder(node),
        }))
    }
}

#[cfg(test)]
mod tests {
    use cmdr_fs::file_identity::FileId;

    use super::*;

    fn entry(node: Option<ListedNode>) -> FileEntry {
        let mut entry = FileEntry::from_listed_text("site.conf", "/etc/site.conf", false, false).expect("a row");
        entry.size = Some(10);
        entry.modified_at = Some(1_000);
        entry.node_id = node;
        entry
    }

    /// An unplugged phone numbers its objects anew.
    #[test]
    fn a_phones_new_object_handle_is_no_change() {
        let mut row = entry(None);
        row.inode = Some(17);
        let look = OriginalLook::of(&row);
        row.inode = Some(4_711);
        assert!(look.is_still(&row));
        row.modified_at = Some(1_001);
        assert!(!look.is_still(&row));
    }

    #[test]
    fn a_look_read_back_from_a_record_still_knows_its_file() {
        for node in [
            None,
            Some(ListedNode::InFolder(7)),
            Some(ListedNode::Whole(FileId::from_stored(3, u128::from(u64::MAX)))),
        ] {
            let entry = entry(node);
            let look = OriginalLook::of(&entry);
            let stored = serde_json::to_string(&look).expect("serializes");
            let read: OriginalLook = serde_json::from_str(&stored).expect("reads back");
            assert_eq!(read, look, "{stored}");
            assert!(read.is_still(&entry), "{stored}");
        }
    }

    /// Two saves of one size within one second.
    #[test]
    fn a_version_tells_apart_what_size_and_date_cant() {
        let tagged = |etag| FileEntry {
            version: VersionTag::of_etag(etag),
            ..entry(None)
        };
        let look = OriginalLook::of(&tagged("\"1\""));
        assert!(look.is_still(&tagged("W/\"1\"")));
        assert!(!look.is_still(&tagged("\"2\"")));
        assert!(!look.is_still(&entry(None)), "the server stopped naming versions");
        let stored = serde_json::to_string(&look).expect("serializes");
        let read: OriginalLook = serde_json::from_str(&stored).expect("reads back");
        assert_eq!(read, look, "{stored}");
    }

    /// A record from before looks carried a version, over a server that names them.
    #[test]
    fn a_look_without_a_version_goes_by_the_rest() {
        let look = OriginalLook::of(&entry(None));
        let mut now = entry(None);
        now.version = VersionTag::of_etag("\"1\"");
        assert!(look.is_still(&now));
        now.size = Some(11);
        assert!(!look.is_still(&now));
    }

    /// What the host's session records hold. A rename here would make every kept edit read as a
    /// conflict after an update.
    #[test]
    fn the_stored_shape_stays() {
        let look = OriginalLook::of(&entry(None));
        assert_eq!(
            serde_json::to_value(look).expect("serializes"),
            serde_json::json!({
                "held": {
                    "isDirectory": false,
                    "isSymlink": false,
                    "size": 10,
                    "modifiedAt": 1000,
                    "inode": null
                },
                "canTell": true,
                "node": null
            })
        );
    }
}
