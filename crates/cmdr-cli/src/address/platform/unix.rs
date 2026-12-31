//! Unix, shared by the macOS and Linux arms: whose a folder is.

use std::io::ErrorKind;
use std::os::unix::fs::MetadataExt;
use std::path::PathBuf;

use crate::address::NoPlace;

/// `folder` if it's a folder of this user's that no one else can write in, a link never. Others may look
/// inside: the socket's own folder keeps them out.
pub(crate) fn if_only_we_can_write_in(folder: PathBuf) -> Result<Option<PathBuf>, NoPlace> {
    // Without the slash at its end, which would follow a link.
    let folder: PathBuf = folder.components().collect();
    let found = match folder.symlink_metadata() {
        Ok(found) => found,
        Err(err) if err.kind() == ErrorKind::NotFound => return Ok(None),
        Err(err) => return Err(NoPlace::Io { at: folder, err }),
    };
    // SAFETY: a plain call with no arguments.
    let me = unsafe { libc::geteuid() };
    match found.is_dir() && found.uid() == me && found.mode() & 0o022 == 0 {
        true => Ok(Some(folder)),
        false => Err(NoPlace::NotOurs),
    }
}

#[cfg(test)]
mod tests {
    use std::fs::{Permissions, create_dir, set_permissions};
    use std::os::unix::fs::{PermissionsExt, symlink};
    use std::path::Path;

    use super::*;

    #[test]
    fn a_folder_somebody_else_could_write_in_is_refused() {
        let root = tempfile::tempdir().expect("tempdir");
        let folder = root.path().join("ours");
        create_dir(&folder).expect("mkdir");
        for (mode, ours) in [
            (0o700, true),
            (0o755, true),
            (0o770, false),
            (0o702, false),
            (0o1777, false),
        ] {
            set_permissions(&folder, Permissions::from_mode(mode)).expect("chmod");
            let answer = if_only_we_can_write_in(folder.clone());
            assert_eq!(matches!(answer, Ok(Some(_))), ours, "{mode:o}: {answer:?}");
            assert_eq!(matches!(answer, Err(NoPlace::NotOurs)), !ours, "{mode:o}");
        }
    }

    #[test]
    fn a_link_or_a_file_is_refused_and_nothing_at_all_is_no_folder() {
        let root = tempfile::tempdir().expect("tempdir");
        let (folder, link, file) = (root.path().join("d"), root.path().join("l"), root.path().join("f"));
        create_dir(&folder).expect("mkdir");
        set_permissions(&folder, Permissions::from_mode(0o700)).expect("chmod");
        symlink(&folder, &link).expect("a link");
        std::fs::write(&file, b"").expect("write");
        for not_ours in [link.clone(), link.join(""), file] {
            assert!(
                matches!(if_only_we_can_write_in(not_ours.clone()), Err(NoPlace::NotOurs)),
                "{not_ours:?}"
            );
        }
        assert!(matches!(if_only_we_can_write_in(root.path().join("gone")), Ok(None)));
    }

    /// `/` is root's, and these tests may run as root, whose own folder it is then.
    #[test]
    fn somebody_elses_folder_is_refused() {
        // SAFETY: a plain call with no arguments.
        if unsafe { libc::geteuid() } == 0 {
            return;
        }
        let answer = if_only_we_can_write_in(Path::new("/").to_path_buf());
        assert!(matches!(answer, Err(NoPlace::NotOurs)));
    }
}
