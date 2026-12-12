//! What a filesystem path lives on: the mount under it, for a stalled listing's wording, and
//! the cloud-only file behind it, for the wait a cloud download gets.

use std::path::Path;

use cmdr_fs::cloud_files::OnlineOnlyFile;

/// One mount-table row, as the kernel lists it.
pub struct MountFacts {
    /// The filesystem type (`"smbfs"`, `"apfs"`, `"nfs4"`).
    pub fs_type: String,
    /// What's mounted (`"//user@nas/share"`, `"/dev/disk3s1"`).
    pub source: String,
}

/// Reads the kernel's mount table, and a file's cloud state.
///
/// ❗ `mount_of` is a lookup by path prefix only: ❌ never a `statfs` on the path, which
/// blocks on the very mount that just stalled. The engine calls it lexically first and only
/// resolves symlinks, off-thread and bounded, when the answer was a local disk.
pub trait MountTable: Send + Sync {
    /// The mount `path` lives on, or `None` when the table can't say.
    fn mount_of(&self, path: &Path) -> Option<MountFacts>;

    /// The cloud-only file a read of native `path` makes its provider download first
    /// (`cmdr_fs::cloud_files::online_only_file_behind`): an archive's own file, for a
    /// listing inside it. Metadata only, so asking downloads nothing, but it's a `stat`: the
    /// engine asks off-thread and bounded (getcmdr/cmdr#1934).
    fn online_only_file_behind(&self, path: &Path) -> Option<OnlineOnlyFile>;
}

/// No mount table: every folder's mount is unknown, and no file is cloud-only.
pub struct NoMountTable;

impl MountTable for NoMountTable {
    fn mount_of(&self, _path: &Path) -> Option<MountFacts> {
        None
    }

    fn online_only_file_behind(&self, _path: &Path) -> Option<OnlineOnlyFile> {
        None
    }
}
