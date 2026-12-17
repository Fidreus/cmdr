//! The macOS arm's refusal narrowing, for the cloud-drive case (cmdr-reports#164).

use super::*;
use cmdr_fs::testing::TestDir;

fn test_dir(name: &str) -> TestDir {
    TestDir::new(name)
}

#[test]
fn a_cloud_drive_permission_refusal_reads_as_the_cloud_drives() {
    let dir = test_dir("trash_cloud_refusal");
    let file = dir.join("report.txt");
    fs::write(&file, "content").unwrap();

    assert_eq!(
        refine_permission_refusal(&file, TrashRefusalKind::NotPermitted, true),
        TrashRefusalKind::CloudDriveRefused
    );
    // A File Provider answers 3328 from run to run for the same item.
    assert_eq!(
        refine_permission_refusal(&file, TrashRefusalKind::NoTrashForVolume, true),
        TrashRefusalKind::CloudDriveRefused
    );
}

#[test]
fn outside_a_cloud_drive_a_missing_trash_keeps_its_own_reason() {
    let dir = test_dir("trash_no_trash_outside_cloud");
    let file = dir.join("report.txt");
    fs::write(&file, "content").unwrap();

    assert_eq!(
        refine_permission_refusal(&file, TrashRefusalKind::NoTrashForVolume, false),
        TrashRefusalKind::NoTrashForVolume
    );
    // `~/.Trash` takes our writes, so a plain 513 stays a permission refusal.
    assert_eq!(
        refine_permission_refusal(&file, TrashRefusalKind::NotPermitted, false),
        TrashRefusalKind::NotPermitted
    );
}

#[test]
fn a_locked_cloud_item_still_reads_as_locked() {
    let dir = test_dir("trash_cloud_locked");
    let file = dir.join("locked.txt");
    fs::write(&file, "content").unwrap();
    let lock = |flag: &str| {
        let done = std::process::Command::new("chflags").arg(flag).arg(&file).status();
        assert!(done.is_ok_and(|status| status.success()), "chflags {flag}");
    };
    lock("uchg");
    let reason = refine_permission_refusal(&file, TrashRefusalKind::NotPermitted, true);
    lock("nouchg");

    assert_eq!(reason, TrashRefusalKind::Locked);
}
