//! macOS: a third-party File Provider drive under `~/Library/CloudStorage/<domain>/`,
//! and the `SF_DATALESS` flag on the item's own `lstat`.

use std::fs::Metadata;
use std::path::{Path, PathBuf};

use cmdr_fs::cloud_provider::{CloudProvider, locate};

/// macOS's "file is dataless object" flag, the bit a File Provider sets when it
/// evicts a file's contents and leaves a stub behind. Finder words it as
/// "online-only"; `stat -f "%Sf"` prints it as `dataless`.
///
/// Defined here because the `libc` crate doesn't export it: its `SF_*` set stops
/// at `SF_SETTABLE`, `SF_ARCHIVED`, `SF_IMMUTABLE`, and `SF_APPEND`. The value is
/// Apple's, from `/Library/Developer/CommandLineTools/SDKs/MacOSX.sdk/usr/include/sys/stat.h:359`
/// (verified on macOS 27.0 / Command Line Tools, 2026-09-17, and confirmed
/// against a real evicted Dropbox file whose `stat -f "%Sf"` reads
/// `compressed,dataless`).
const SF_DATALESS: u32 = 0x4000_0000;

/// Strictly inside `~/Library/CloudStorage/<domain>/`, the online-only routing's
/// place half. Pure (path comparison only, no disk): [`known_cloud_drive`] minus
/// iCloud Drive.
///
/// ❌ NOT iCloud Drive (`~/Library/Mobile Documents/com~apple~CloudDocs/`): its
/// synced trash takes an online-only item WITHOUT downloading it (the
/// `ProviderTrash` route, `delete/trash/platform/routes.rs`), so the reason this
/// routing exists, the download, never comes up there, and its trash stays a trash.
pub(crate) fn is_inside_known_cloud_drive(home: &Path, path: &Path) -> bool {
    known_cloud_drive(home, path).is_some_and(|provider| provider != CloudProvider::ICloudDrive)
}

/// The provider of the cloud drive symlink-resolved `path` sits strictly inside,
/// iCloud Drive included, by path alone (no disk): the `CloudStorage` and
/// `Mobile Documents` layout. [`cloud_drive_holding`] adds iCloud's "Desktop &
/// Documents Folders", which no path rule can see.
///
/// Three deliberate exclusions:
/// - **A provider we don't know by name**
///   ([`CloudProvider::keeps_deleted_items_recoverable`]): a `CloudStorage`
///   directory isn't always a cloud service. MacDroid publishes an Android phone
///   as one, and a delete there is final, so it keeps the OS trash and its
///   refusal instead of a dialog promising a copy that doesn't exist.
/// - **The `CloudStorage` container itself**, which holds no user data.
/// - **A drive's own root** (`…/CloudStorage/Dropbox`): deleting a whole cloud
///   root permanently would take the account's entire local copy with it, so that
///   one stays with the OS trash and its refusal.
pub(crate) fn known_cloud_drive(home: &Path, path: &Path) -> Option<CloudProvider> {
    holding_by_path(home, path).map(|holding| holding.provider)
}

/// A known cloud drive an item sits strictly inside.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct DriveHolding {
    /// Whose drive.
    pub provider: CloudProvider,
    /// The drive's root, whose trash folder is the drive's own (`trash_dir_for_path`
    /// on it). For iCloud Drive that's `~/Library/Mobile Documents/com~apple~CloudDocs`,
    /// whose trash is `~/Library/Mobile Documents/.Trash`, also for an item in a
    /// synced `~/Documents`.
    pub root: PathBuf,
}

/// The value prefix of `com.apple.file-provider-domain-id` on an iCloud Drive
/// domain root: `com.apple.CloudDocs.iCloudDriveFileProvider/<domain>`.
const ICLOUD_DOMAIN_ID_PREFIX: &str = "com.apple.CloudDocs.";

/// The known cloud drive `path` sits strictly inside, symlinks above the leaf
/// resolved, iCloud Drive included. The trash's refusal routes ask it, once per
/// refused item (`delete/trash/platform/macos/`).
pub(crate) fn cloud_drive_holding(path: &Path) -> Option<DriveHolding> {
    let home = super::super::canonical_home()?;
    let resolved = super::super::SiblingResolver::default().resolve(path)?;
    holding_with(&home, &resolved, &|dir| {
        dir.to_str().and_then(cmdr_fs::file_provider::domain_id_for_dir)
    })
}

/// [`cloud_drive_holding`] against an injected `home` and domain-root marker read.
///
/// iCloud's "Desktop & Documents Folders" keeps `~/Desktop` and `~/Documents` where
/// they are and makes each an iCloud domain root of its own (marked
/// `com.apple.file-provider-domain-id: com.apple.CloudDocs.…`), with
/// `com~apple~CloudDocs/Documents` a link the OTHER way, so resolving links finds
/// nothing. The nearest marked folder above the item, below `home`, answers instead.
/// That folder's `trash_dir_for_path` names a `~/Documents/.Trash` that doesn't
/// exist (#165's errno 2), so the root stays iCloud Drive's, where Finder puts such
/// an item (verified on macOS 27.2.1 with the setting on, `xattr`, `readlink`, and
/// Finder over AppleScript, 2026-12-18). The marker is private to Apple: without it
/// an item there keeps today's refusal, nothing worse.
pub(crate) fn holding_with(
    home: &Path,
    path: &Path,
    domain_id_for: &dyn Fn(&Path) -> Option<String>,
) -> Option<DriveHolding> {
    if let Some(holding) = holding_by_path(home, path) {
        return Some(holding);
    }
    // `skip(1)`: an item is never its own drive, so `~/Documents` itself keeps the
    // OS trash and its refusal, like any drive root.
    let marked = path
        .ancestors()
        .skip(1)
        .take_while(|dir| dir.starts_with(home) && *dir != home)
        .find_map(domain_id_for)?;
    marked.starts_with(ICLOUD_DOMAIN_ID_PREFIX).then(|| DriveHolding {
        provider: CloudProvider::ICloudDrive,
        // allowed-std-join: trash runs on the local `root` disk only
        root: home.join(cmdr_fs::cloud_provider::ICLOUD_DRIVE_SUBPATH),
    })
}

fn holding_by_path(home: &Path, path: &Path) -> Option<DriveHolding> {
    let found = locate(home, path)?;
    (found.drive.provider.keeps_deleted_items_recoverable() && path != found.root).then_some(DriveHolding {
        provider: found.drive.provider,
        root: found.root,
    })
}

pub(crate) fn metadata_is_online_only(metadata: &Metadata) -> bool {
    use std::os::macos::fs::MetadataExt;
    metadata.st_flags() & SF_DATALESS != 0
}
