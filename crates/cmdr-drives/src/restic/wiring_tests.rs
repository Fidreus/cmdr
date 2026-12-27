//! The memo check the agent's rename plan asks: only a view the hub confirmed answers true.

use cmdr_fs::app_path::AppPathBuf;
use cmdr_fs::testing::test_volume_id;
use cmdr_fs::volume::VolumeId;
use cmdr_listing::testing::app_text;

/// The agent's rename plan asks the memo alone: a view the route confirmed is
/// refused, a folder the hub never met isn't, and nothing is read to find out.
#[test]
fn the_memo_check_answers_only_what_the_hub_confirmed() {
    // An in-memory share's path: `/`-rooted reads as an app path on every host, Windows too.
    let in_view = |volume_id: &VolumeId, path: &str| {
        crate::testing::restic().memo_says_in_a_restic_view(volume_id, &app_text(path))
    };
    let repo = "/share/backups/test-restic";
    let inside = "/share/backups/test-restic/Browse snapshots/latest/a.txt";
    assert!(!in_view(&test_volume_id("memo-check"), inside), "never met");

    crate::testing::restic()
        .repos()
        .overlay_row(&test_volume_id("memo-check"), &app_text(repo));
    assert!(in_view(&test_volume_id("memo-check"), inside));
    assert!(!in_view(
        &test_volume_id("memo-check"),
        "/share/backups/test-restic/config"
    ));
    assert!(!in_view(&test_volume_id("another-volume"), inside), "keyed by volume");
}

/// A repo on a `scheme://` parent is keyed by its whole remote root, so the
/// memo the overlay seeded answers for paths inside its view (#1308).
#[test]
fn the_memo_check_keeps_a_remote_root_whole() {
    crate::testing::restic().repos().overlay_row(
        &test_volume_id("memo-check-remote"),
        &cmdr_fs::testing::app_path_of_wire("sftp://nas/backups"),
    );
    assert!(crate::testing::restic().memo_says_in_a_restic_view(
        &test_volume_id("memo-check-remote"),
        &AppPathBuf::from_text("sftp://nas/backups/Browse snapshots/latest/a.txt").expect("an sftp path"),
    ));
}
