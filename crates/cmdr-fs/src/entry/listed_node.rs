//! [`ListedNode`]: which node a listing says a row is.

use crate::file_identity::FileId;

/// Which node a listed row is, as its listing named it ([`FileEntry::node_id`](super::FileEntry::node_id)).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ListedNode {
    /// Device and node both (NFS: the export's `fsid` and the `fileid`).
    Whole(FileId),
    /// The node number alone, on the device of the folder that lists it (SMB:
    /// a listing names each row's index number but not the volume serial). A
    /// folder that isn't a link sits on its parent's volume: on Samba the serial
    /// is the share's, and a Windows folder on another volume is a mount point,
    /// which lists as a link.
    InFolder(u64),
}

impl ListedNode {
    /// The full id, given the id of the folder that listed this row: `None` for
    /// a bare node number when that folder's id is unknown.
    pub fn under(self, folder: Option<FileId>) -> Option<FileId> {
        match self {
            Self::Whole(id) => Some(id),
            Self::InFolder(node) => folder.map(|folder| FileId::from_parts(folder.device(), u128::from(node))),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_whole_node_needs_no_folder() {
        let id = FileId::from_stored(7, 42);
        assert_eq!(ListedNode::Whole(id).under(None), Some(id));
    }

    #[test]
    fn a_bare_node_takes_its_folders_device() {
        let folder = FileId::from_stored(7, 1);
        assert_eq!(
            ListedNode::InFolder(42).under(Some(folder)),
            Some(FileId::from_stored(7, 42))
        );
        assert_eq!(ListedNode::InFolder(42).under(None), None, "no folder, no device");
    }
}
