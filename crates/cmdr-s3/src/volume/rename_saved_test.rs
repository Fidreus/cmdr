//! A small file's rename while another writer saves over it: the delete that
//! ends the rename never takes a version the copy doesn't hold.

use std::time::Duration;

use cmdr_fs::volume::{Volume, VolumeError};

use super::fake_s3::FakeS3;
use super::test_support::at;

/// Saved right before the copy, and right after it: the HEAD of the original
/// and the HEAD that proves the copy are on either side of it.
#[tokio::test(flavor = "multi_thread")]
async fn a_file_saved_during_its_rename_stays() {
    for looked_at in ["draft.txt", "final.txt"] {
        let s3 = FakeS3::start(Duration::ZERO).await;
        s3.seed("draft.txt", 5);
        let volume = s3.volume();
        s3.replace_after_head_of(looked_at, "draft.txt");

        let renamed = volume
            .rename(&at(&volume, "draft.txt"), &at(&volume, "final.txt"), false)
            .await;

        assert!(
            matches!(&renamed, Err(VolumeError::SourceChanged(_))),
            "saved after the HEAD of {looked_at}: {renamed:?}"
        );
        assert!(s3.object("draft.txt").is_some(), "the save stays");
        assert!(s3.object("final.txt").is_none(), "nothing is left at the new name");
    }
}

/// Over a file the person agreed to replace, the copy stays as well: what it
/// replaced is gone, so taking it back would leave that name empty.
#[tokio::test(flavor = "multi_thread")]
async fn a_file_saved_during_a_replacing_rename_leaves_both() {
    let s3 = FakeS3::start(Duration::ZERO).await;
    s3.seed("draft.txt", 5);
    s3.seed("final.txt", 9);
    let volume = s3.volume();
    s3.replace_after_head_of("final.txt", "draft.txt");

    let renamed = volume
        .rename(&at(&volume, "draft.txt"), &at(&volume, "final.txt"), true)
        .await;

    assert!(matches!(&renamed, Err(VolumeError::SourceChanged(_))), "{renamed:?}");
    assert!(s3.object("draft.txt").is_some(), "the save stays");
    assert_eq!(s3.object("final.txt").expect("the copy").len, 5);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_file_nobody_saves_moves() {
    let s3 = FakeS3::start(Duration::ZERO).await;
    s3.seed("draft.txt", 5);
    let volume = s3.volume();

    volume
        .rename(&at(&volume, "draft.txt"), &at(&volume, "final.txt"), false)
        .await
        .expect("it moves");

    assert!(s3.object("draft.txt").is_none());
    assert!(s3.object("final.txt").is_some());
}
