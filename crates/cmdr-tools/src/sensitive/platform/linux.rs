//! Linux: the XDG base dirs, which browsers and mail clients follow as well as tools
//! (Chrome's profile sits under `$XDG_CONFIG_HOME`, Firefox's from 147 on).

use std::path::{Path, PathBuf};

use super::{Dir, XDG_VARS, dirs_from};

pub(crate) fn moved_dirs() -> Vec<(Dir, PathBuf)> {
    dirs_from(XDG_VARS, |name| std::env::var_os(name))
}

/// The folders a desktop makes for each mount and removes with it: GVfs's shares and phones
/// (`/run/user/<uid>/gvfs/<share>`) and udisks' disks (`/run/media/<user>/<disk>`, on Debian and
/// Ubuntu `/media/<user>/<disk>`).
///
/// ❗ A mount point someone made by hand (`/mnt/nas` in `fstab`) stays as an empty folder, and isn't
/// told here: what's asked about then really is that folder, on this disk, until the mount is back.
/// While Cmdr's own connection to such a share is down, the engine believes no answer
/// (`crates/cmdr-operations/src/protected_check.rs`).
pub(crate) fn is_gone_mount(folder: &Path) -> bool {
    let user = std::env::var("USER").ok();
    folder
        .parent()
        .is_some_and(|parent| holds_a_folder_per_mount(parent, user.as_deref()))
}

/// `/media/<name>` counts for `user` alone: any other may be a mount point somebody made by hand,
/// where a missing folder is one yet to be made.
fn holds_a_folder_per_mount(folder: &Path, user: Option<&str>) -> bool {
    let Some(parts) = folder
        .strip_prefix("/")
        .ok()
        .and_then(|rest| rest.iter().map(|part| part.to_str()).collect::<Option<Vec<_>>>())
    else {
        return false;
    };
    match parts.as_slice() {
        ["run", "user", _, "gvfs"] | ["run", "media", _] => true,
        ["media", name] => Some(*name) == user,
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::super::super::physical::{Spelling, of_entry};
    use super::*;
    use cmdr_operations::host::Grounds;

    #[test]
    fn a_share_that_is_gone_is_no_answer_not_a_folder_to_come() {
        let entry = "/run/user/4294967/gvfs/smb-share:server=testnas.local,share=trip/x";
        assert_eq!(of_entry(entry), Spelling::Unchecked(Grounds::NO_ANSWER));
    }

    #[test]
    fn only_the_folders_a_desktop_makes_per_mount_count() {
        // allowed-native-text: fixed Linux folders, native by definition
        let holds = |path: &str| holds_a_folder_per_mount(Path::new(path), Some("test_user_1"));
        assert!(holds("/run/user/1000/gvfs"));
        assert!(holds("/run/media/test_user_1"));
        assert!(holds("/media/test_user_1"));
        for other in [
            "/",
            "/media",
            "/media/usb",
            "/mnt",
            "/mnt/nas",
            "/run/user/1000",
            "/home/test_user_1",
        ] {
            assert!(!holds(other), "{other}");
        }
    }
}
