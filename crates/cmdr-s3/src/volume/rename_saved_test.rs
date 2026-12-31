//! A small file's rename while another writer saves over it: the delete that
//! ends the rename never takes a version the copy doesn't hold.

use std::time::Duration;

use cmdr_fs::entry::FileEntry;
use cmdr_fs::volume::{AsListed, Volume, VolumeError};

use super::S3Volume;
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

    assert_copy_stays(&renamed);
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

/// ❗ The answer that says "nothing was saved" is for a name that's free again. This one names the copy.
fn assert_copy_stays(renamed: &Result<(), VolumeError>) {
    assert!(
        matches!(renamed, Err(VolumeError::SourceChangedCopyStays { path, copy })
            if path.ends_with("draft.txt") && copy.ends_with("final.txt")),
        "{renamed:?}"
    );
}

async fn renamed(volume: &S3Volume) -> Result<(), VolumeError> {
    volume
        .rename(&at(volume, "draft.txt"), &at(volume, "final.txt"), false)
        .await
}

/// ❗ An ETag is the content's: the same bytes that somebody else put at the new name are theirs,
/// and with the original saved over, the last ones there are.
#[tokio::test(flavor = "multi_thread")]
async fn the_same_bytes_from_somebody_else_stay_at_the_new_name() {
    let s3 = FakeS3::start(Duration::ZERO).await;
    s3.seed("draft.txt", 5);
    let volume = s3.volume();
    s3.replace_after_head_of("final.txt", "draft.txt");
    s3.save_the_same_bytes_after_heads("final.txt", 1);

    assert_copy_stays(&renamed(&volume).await);
    assert_eq!(s3.object("final.txt").expect("theirs").second, 30);
    assert!(s3.object("draft.txt").is_some());
}

/// A server that won't delete the copy again leaves two whole files, and the person hears of both.
#[tokio::test(flavor = "multi_thread")]
async fn a_copy_that_cant_go_again_is_named() {
    let s3 = FakeS3::start(Duration::ZERO).await;
    s3.seed("draft.txt", 5);
    let volume = s3.volume();
    s3.replace_after_head_of("final.txt", "draft.txt");
    s3.refuse_deletes();

    assert_copy_stays(&renamed(&volume).await);
    assert!(s3.object("draft.txt").is_some() && s3.object("final.txt").is_some());
}

/// ❗ When the last look gets no answer, nothing goes: both files are there, whole.
#[tokio::test(flavor = "multi_thread")]
async fn a_last_look_that_fails_deletes_nothing() {
    let s3 = FakeS3::start(Duration::ZERO).await;
    s3.seed("draft.txt", 5);
    let volume = s3.volume();
    s3.fault_heads_of("draft.txt", 1);

    let renamed = renamed(&volume).await;

    assert!(renamed.is_err(), "{renamed:?}");
    assert!(s3.object("draft.txt").is_some() && s3.object("final.txt").is_some());
    assert_eq!(s3.deletes(), 0);
}

/// An original that somebody deleted meanwhile has its copy, and a delete now could only take what
/// comes to that name next.
#[tokio::test(flavor = "multi_thread")]
async fn an_original_that_went_meanwhile_is_not_deleted_again() {
    let s3 = FakeS3::start(Duration::ZERO).await;
    s3.seed("draft.txt", 5);
    let volume = s3.volume();
    s3.delete_after_heads("final.txt", 1, "draft.txt");

    renamed(&volume).await.expect("it moved");

    assert!(s3.object("final.txt").is_some());
    assert_eq!(s3.deletes(), 0);
}

async fn row_of(volume: &S3Volume, name: &str) -> FileEntry {
    let file = at(volume, name);
    volume
        .list_directory(volume.root(), None)
        .await
        .expect("a listing")
        .into_iter()
        .find(|row| row.path == file)
        .expect("its row")
}

/// Held to its row, a file goes with no request more than a plain rename, and one saved since the
/// listing stays, untouched and uncopied.
#[tokio::test(flavor = "multi_thread")]
async fn a_file_goes_only_as_its_row_has_it() {
    let requests = |s3: &FakeS3| s3.requests_about("draft.txt") + s3.requests_about("final.txt") + s3.listed().len();
    let mut asked = Vec::new();
    for held_to_its_row in [false, true] {
        let s3 = FakeS3::start(Duration::ZERO).await;
        // The date a HEAD shows is the source's own, ❗ which no row has.
        s3.seed_with_meta("draft.txt", 5, &["x-amz-meta-mtime: 1600000000"]);
        let volume = s3.volume();
        let row = row_of(&volume, "draft.txt").await;
        let before = requests(&s3);
        let (from, to) = (at(&volume, "draft.txt"), at(&volume, "final.txt"));
        match held_to_its_row {
            true => assert_eq!(
                volume.rename_as_listed(&from, &to, &row).await.expect("it moves"),
                AsListed::Renamed
            ),
            false => volume.rename(&from, &to, false).await.expect("it moves"),
        }
        assert!(s3.object("draft.txt").is_none() && s3.object("final.txt").is_some());
        asked.push(requests(&s3) - before);
    }
    assert_eq!(asked[0], asked[1]);

    let s3 = FakeS3::start(Duration::ZERO).await;
    s3.seed("draft.txt", 5);
    let volume = s3.volume();
    let row = row_of(&volume, "draft.txt").await;
    s3.replace("draft.txt");
    let held = volume
        .rename_as_listed(&at(&volume, "draft.txt"), &at(&volume, "final.txt"), &row)
        .await;
    assert_eq!(held.expect("an answer"), AsListed::NotAsListed);
    assert!(s3.object("draft.txt").is_some() && s3.object("final.txt").is_none());
}
