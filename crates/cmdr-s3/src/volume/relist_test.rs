//! `list_files_again` asks for the stretch of a listing its files cover, against a fake that pages
//! as S3 does: a folder of thousands is asked about once per batch, so listing it whole each time
//! costs a request per thousand files per batch, and its first page is old by the time it's done.

use std::collections::{BTreeSet, HashMap};
use std::time::Duration;

use cmdr_fs::app_path::{AppPathBuf, PathArithmetic};
use cmdr_fs::entry::FileEntry;
use cmdr_fs::volume::Volume;

use super::fake_s3::FakeS3;
use super::test_support::at;

fn names(rows: &[FileEntry]) -> BTreeSet<String> {
    rows.iter().map(|row| row.name.wire().into_owned()).collect()
}

#[tokio::test(flavor = "multi_thread")]
async fn a_batch_of_a_big_folder_is_asked_about_in_one_request() {
    let s3 = FakeS3::start(Duration::ZERO).await;
    let key = |n: usize| format!("docs/f{n:05}.txt");
    for n in 0..3_000 {
        s3.seed(&key(n), 4);
    }
    // Another folder's keys, before and after.
    s3.seed("a.txt", 1);
    s3.seed("docs2/z.txt", 1);
    let volume = s3.volume();
    let folder = at(&volume, "docs");
    let whole: HashMap<String, FileEntry> = (volume.list_directory(&folder, None).await.expect("a listing"))
        .into_iter()
        .map(|row| (row.name.wire().into_owned(), row))
        .collect();
    let before = s3.listed().len();

    for start in [0, 1_000, 2_000] {
        let batch: Vec<AppPathBuf> = (start..start + 1_000).map(|n| at(&volume, &key(n))).collect();
        let rows = volume.list_files_again(&folder, &batch).await.expect("rows");
        assert_eq!(rows.len(), 1_000, "from {start}");
        // The very rows of the listing they were first seen in, or nothing would match.
        for row in &rows {
            let listed = &whole[&*row.name.wire()];
            assert_eq!(listed.path, row.path);
            assert_eq!((listed.size, listed.modified_at), (row.size, row.modified_at));
            assert!(row.modified_at.is_some());
        }
    }
    assert_eq!(s3.listed().len() - before, 3, "one request a batch");
}

/// Files that went, files that came, and a batch in any order: what's there comes back.
#[tokio::test(flavor = "multi_thread")]
async fn only_what_is_still_there_has_a_row() {
    let s3 = FakeS3::start(Duration::ZERO).await;
    for key in [
        "docs/a.txt",
        "docs/a+b.txt",
        "docs/new.txt",
        "docs/z.txt",
        "docs/zz.txt",
    ] {
        s3.seed(key, 4);
    }
    let volume = s3.volume();
    let folder = at(&volume, "docs");
    let ask = |keys: &[&str]| -> Vec<AppPathBuf> { keys.iter().map(|key| at(&volume, key)).collect() };

    let rows = volume
        .list_files_again(
            &folder,
            &ask(&["docs/z.txt", "docs/gone.txt", "docs/a.txt", "docs/a+b.txt"]),
        )
        .await
        .expect("rows");
    assert_eq!(names(&rows), ["a+b.txt", "a.txt", "z.txt"].map(String::from).into());

    let rows = volume
        .list_files_again(&folder, &ask(&["docs/gone.txt"]))
        .await
        .expect("rows");
    assert!(rows.is_empty());
    let rows = volume.list_files_again(&folder, &[]).await.expect("rows");
    assert!(rows.is_empty(), "nothing asked");
}

/// A bucket's own top has no prefix to list under.
#[tokio::test(flavor = "multi_thread")]
async fn files_at_the_top_of_a_bucket_are_asked_about_too() {
    let s3 = FakeS3::start(Duration::ZERO).await;
    s3.seed("a.txt", 4);
    let volume = s3.volume();
    let file = at(&volume, "a.txt");
    let top = file.parent().expect("a folder").to_owned();

    let rows = volume.list_files_again(&top, &[file]).await.expect("rows");

    assert_eq!(names(&rows), ["a.txt"].map(String::from).into());
}
