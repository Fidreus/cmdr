#![cfg(unix)] // POSIX-only cells: `LocalPosixVolume`, POSIX modes, or errnos (windows-port plan, tasks 35 and 36).

use super::*;

/// ❗ A mounted SMB/AFP share has no scheme, so a refusal on one used to read the
/// errno (or nothing), which sent a delete to Finder's Locked box. The file server
/// said no, so the advice is the server's. The errno still rides for the details,
/// and the folder goes: `access(W_OK)` proves nothing about a share.
#[test]
fn a_refusal_on_a_mounted_share_is_the_servers_whatever_the_errno() {
    for errno in [None, Some(libc::EACCES), Some(libc::EPERM)] {
        let WriteOperationError::PermissionDenied {
            refusal,
            errno: kept,
            refused_folder,
            ..
        } = WriteOperationError::permission_denied_on(
            "/Volumes/testshare/a.txt".to_string(),
            "denied".to_string(),
            errno,
            Some(folder("/Volumes/testshare", true)),
            None,
            true,
        )
        else {
            panic!("expected PermissionDenied");
        };
        assert_eq!(refusal, PermissionRefusal::Server, "{errno:?}");
        assert_eq!(kept, errno);
        assert_eq!(refused_folder, None);
    }
}

fn folder(path: &str, ours: bool) -> RefusingFolder {
    RefusingFolder {
        path: path.to_string(),
        ours,
    }
}

/// ❗ "You may need administrator rights" is untrue over a folder of the person's own that's only
/// read-only. A lock (`EPERM`) keeps its own advice whoever owns the folder.
#[test]
fn a_refusal_off_a_share_reads_its_errno_and_whose_the_folder_is() {
    for (errno, ours, expected) in [
        (libc::EACCES, false, PermissionRefusal::FolderPermissions),
        (libc::EACCES, true, PermissionRefusal::OwnFolderReadOnly),
        (libc::EPERM, true, PermissionRefusal::SystemProtected),
    ] {
        let WriteOperationError::PermissionDenied {
            refusal,
            refused_folder,
            ..
        } = WriteOperationError::permission_denied_on(
            "/Users/test_user_1/a.txt".to_string(),
            "denied".to_string(),
            Some(errno),
            Some(folder("/Users/test_user_1", ours)),
            None,
            false,
        )
        else {
            panic!("expected PermissionDenied");
        };
        assert_eq!(refusal, expected, "{errno} {ours}");
        assert_eq!(refused_folder.as_deref(), Some("/Users/test_user_1"));
    }
}
