//! The folders an OS sets up by itself: which path IS one of them, on whose disk
//! layout, and where the home folder's own are. [`OwnerQuestion::of`] asks this
//! first, before any app or installer.
//!
//! [`OwnerQuestion::of`]: super::OwnerQuestion::of

use serde::{Deserialize, Serialize};

use super::{OwnerClaim, under};
use crate::text::ItemText;

/// A folder the OS sets up and expects to find. Each is the folder itself, never
/// something inside it: a file in `~/Downloads` is the person's own.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub enum StandardFolder {
    /// The person's home folder.
    Home,
    /// `~/Desktop`.
    Desktop,
    /// `~/Documents`.
    Documents,
    /// `~/Downloads`.
    Downloads,
    /// `~/Movies`.
    Movies,
    /// `~/Music`.
    Music,
    /// `~/Pictures`.
    Pictures,
    /// `~/Public`.
    Public,
    /// `~/Videos`: Linux's (XDG's) home for videos.
    Videos,
    /// `~/Templates`: Linux's (XDG's) folder of new-document templates.
    Templates,
    /// `~/Library`: the person's settings and app data.
    HomeLibrary,
    /// `~/Applications`: apps installed for this person alone.
    HomeApplications,
    /// `/Applications`.
    Applications,
    /// `/Library`: settings and data for everyone on the computer.
    Library,
    /// `/System`: macOS itself.
    System,
    /// `/Users`: every account's home folder.
    Users,
    /// `/`: the top of the startup disk.
    StartupDisk,
}

/// Whose folder layout the item's disk follows, which decides which folders are the
/// OS's own. The host says (this crate reads no OS): an item on this computer's own
/// disk follows the OS Cmdr runs on.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DiskLayout {
    /// A Mac's own disk: `/Applications`, `/System`, `~/Library`, and `~/Movies`
    /// are the OS's too.
    Mac,
    /// A Linux computer's own disk: the shared set plus XDG's `~/Videos` and
    /// `~/Templates`. A Linux `~/Applications` of AppImages is an ordinary folder.
    Linux,
    /// Any other disk (Windows): only the home folder, the children every desktop
    /// shares with the Mac, and the disk's top.
    Other,
}

/// The home folder's standard children every desktop sets up, by their English
/// name. On a Mac that's the name ON DISK: Finder may show a translated name
/// (`.localized`), and the path stays English.
const HOME_STANDARD_FOLDERS: [(&str, StandardFolder); 6] = [
    ("Desktop", StandardFolder::Desktop),
    ("Documents", StandardFolder::Documents),
    ("Downloads", StandardFolder::Downloads),
    ("Music", StandardFolder::Music),
    ("Pictures", StandardFolder::Pictures),
    ("Public", StandardFolder::Public),
];

/// The home folder's standard children only a Mac sets up.
const MAC_HOME_STANDARD_FOLDERS: [(&str, StandardFolder); 3] = [
    ("Movies", StandardFolder::Movies),
    ("Library", StandardFolder::HomeLibrary),
    ("Applications", StandardFolder::HomeApplications),
];

/// The home folder's standard children only Linux sets up, by XDG's English
/// defaults. A desktop in another language names all eight its own way
/// (`user-dirs.dirs`), which the host reads into [`HomeFolders::linux`].
const LINUX_HOME_STANDARD_FOLDERS: [(&str, StandardFolder); 2] = [
    ("Videos", StandardFolder::Videos),
    ("Templates", StandardFolder::Templates),
];

/// The startup disk's standard folders only a Mac has. Its top, `/`, is every
/// disk's.
const MAC_ROOT_STANDARD_FOLDERS: [(&str, StandardFolder); 4] = [
    ("/Applications", StandardFolder::Applications),
    ("/Library", StandardFolder::Library),
    ("/System", StandardFolder::System),
    ("/Users", StandardFolder::Users),
];

/// The person's home folder and where its standard children are, which the host
/// says: on Linux, `user-dirs.dirs` puts them under the desktop's own names
/// (`~/Videók`), anywhere on the disk.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HomeFolders {
    /// Whose folder layout the disk follows, which also decides the folders
    /// outside home (`/Applications` on a Mac).
    pub(super) layout: DiskLayout,
    /// The home folder, without a trailing `/`. Empty: there is none.
    pub(super) home: String,
    /// Each standard child by its whole path, without a trailing `/`.
    folders: Vec<(String, StandardFolder)>,
    /// Whether a file manager shows these folders by their name on disk (Linux),
    /// so the card names them that way too. A Mac's Finder and Windows' Explorer
    /// show their own translated names, so there the card words the folder.
    named_on_disk: bool,
}

impl HomeFolders {
    /// The standard children a disk with `layout` sets up, under their English
    /// names in `home`.
    pub fn english(home: &str, layout: DiskLayout) -> HomeFolders {
        let home = home.trim_end_matches('/');
        let os_folders: &[(&str, StandardFolder)] = match layout {
            DiskLayout::Mac => &MAC_HOME_STANDARD_FOLDERS,
            DiskLayout::Linux => &LINUX_HOME_STANDARD_FOLDERS,
            DiskLayout::Other => &[],
        };
        HomeFolders {
            layout,
            home: home.to_string(),
            folders: HOME_STANDARD_FOLDERS
                .iter()
                .chain(os_folders)
                .map(|(name, folder)| (format!("{home}/{name}"), *folder))
                .collect(),
            named_on_disk: layout == DiskLayout::Linux,
        }
    }

    /// A Linux computer's own home whose standard children are where `folders` says (absolute
    /// paths, read from `user-dirs.dirs`), each named as it is on disk. A folder
    /// it leaves out has none; one pointed at the home folder is the home folder.
    pub fn linux(home: &str, folders: impl IntoIterator<Item = (StandardFolder, String)>) -> HomeFolders {
        let home = home.trim_end_matches('/');
        HomeFolders {
            layout: DiskLayout::Linux,
            home: home.to_string(),
            folders: folders
                .into_iter()
                .map(|(folder, path)| (path.trim_end_matches('/').to_string(), folder))
                .filter(|(path, _)| !path.is_empty() && path != home)
                .collect(),
            named_on_disk: true,
        }
    }
}

/// The standard folder `path` (no trailing `/`, except `/` itself) IS, in `home`,
/// with its name on disk when the card names it so.
pub(super) fn standard_folder(path: &str, home: &HomeFolders) -> Option<OwnerClaim> {
    let claim = |folder, name: Option<&str>| OwnerClaim::StandardFolder {
        folder,
        name: name.map(ItemText::new),
    };
    if !home.home.is_empty() && under(path, &home.home) == Some("") {
        return Some(claim(StandardFolder::Home, None));
    }
    if let Some((at, folder)) = home.folders.iter().find(|(at, _)| at == path) {
        let name = at.rsplit('/').next().filter(|_| home.named_on_disk);
        return Some(claim(*folder, name));
    }
    let path = if path.is_empty() { "/" } else { path };
    if path == "/" {
        return Some(claim(StandardFolder::StartupDisk, None));
    }
    (home.layout == DiskLayout::Mac)
        .then(|| MAC_ROOT_STANDARD_FOLDERS.iter().find(|(known, _)| *known == path))
        .flatten()
        .map(|(_, folder)| claim(*folder, None))
}
