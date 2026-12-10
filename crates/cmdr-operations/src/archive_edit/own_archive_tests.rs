//! `own_archive.rs`: which landings put something on the archive they're read
//! from. The source volume here is a plain double standing in for the
//! archive's reader: the guard asks it only whether an entry is there, and
//! compares its lane with the destination's.

use std::sync::Arc;

use cmdr_fs::app_path::{AppPathBuf, PathArithmetic, PathFlavor};
use cmdr_fs::volume::{InMemoryVolume, RoutedKind, Volume};

use super::own_archive::refuse_landing_on_its_own_archive;
use crate::types::{TransferLeaves, WriteOperationError};

/// A fixture path on the in-memory doubles: a POSIX volume path on every host (`from_text`
/// reads this host's flavor, which refuses `/a` on Windows).
fn app(text: &str) -> AppPathBuf {
    AppPathBuf::parse(text, PathFlavor::Posix).expect("an app path")
}

async fn archive_reader(entries: &[&str]) -> (Arc<InMemoryVolume>, Arc<dyn Volume>) {
    let reader = Arc::new(InMemoryVolume::new("test_archive").with_lane_key("test_drive"));
    for entry in entries {
        let entry = app(entry);
        let folder = entry.parent().expect("an entry sits in a folder");
        reader.create_directory_all(folder).await.expect("its folder seeds");
        reader
            .import_file_at(&entry, b"test bytes".to_vec(), None)
            .await
            .expect("an entry seeds");
    }
    let volume: Arc<dyn Volume> = Arc::clone(&reader) as Arc<dyn Volume>;
    (reader, volume)
}

async fn refusal(
    source: &Arc<dyn Volume>,
    sources: &[&str],
    dest_volume: &Arc<dyn Volume>,
    dest: &str,
) -> Option<(String, String)> {
    let sources: Vec<AppPathBuf> = sources.iter().map(|source| app(source)).collect();
    let dest = app(dest);
    let leaves = TransferLeaves::default();
    match refuse_landing_on_its_own_archive(source, Some(RoutedKind::Archive), &sources, dest_volume, &dest, &leaves)
        .await
    {
        Ok(()) => None,
        Err(WriteOperationError::LandsOnItsOwnArchive { source, archive }) => Some((source, archive)),
        Err(other) => panic!("not this refusal: {other:?}"),
    }
}

#[tokio::test]
async fn an_entry_named_like_its_archive_is_refused_onto_the_archives_folder() {
    let (_, volume) = archive_reader(&["/docs/box.zip/box.zip"]).await;
    assert_eq!(
        refusal(&volume, &["/docs/box.zip/box.zip"], &volume, "/docs").await,
        Some(("/docs/box.zip/box.zip".to_owned(), "/docs/box.zip".to_owned()))
    );
    // A case variant lands on the same name where names fold.
    let (_, volume) = archive_reader(&["/docs/box.zip/BOX.ZIP"]).await;
    assert!(
        refusal(&volume, &["/docs/box.zip/BOX.ZIP"], &volume, "/docs")
            .await
            .is_some()
    );
}

#[tokio::test]
async fn a_folder_merged_over_the_archives_folder_is_refused_only_when_it_holds_the_archives_name() {
    let (reader, volume) = archive_reader(&["/test/docs/box.zip/docs/box.zip", "/test/docs/box.zip/docs/a.txt"]).await;
    assert_eq!(
        refusal(&volume, &["/test/docs/box.zip/docs"], &volume, "/test").await,
        Some(("/test/docs/box.zip/docs".to_owned(), "/test/docs/box.zip".to_owned()))
    );
    // The same folder without an entry at the archive's place merges harmlessly.
    reader
        .delete(cmdr_fs::app_path!("/test/docs/box.zip/docs/box.zip"))
        .await
        .expect("the entry goes");
    assert_eq!(
        refusal(&volume, &["/test/docs/box.zip/docs"], &volume, "/test").await,
        None
    );
}

#[tokio::test]
async fn an_ordinary_extract_passes() {
    let (_, volume) = archive_reader(&["/docs/box.zip/box.zip", "/docs/box.zip/a.txt"]).await;
    let other_drive: Arc<dyn Volume> = Arc::new(InMemoryVolume::new("test_other").with_lane_key("test_other_drive"));
    // Another folder, another name, or another drive reaches nothing of the archive.
    assert_eq!(
        refusal(&volume, &["/docs/box.zip/box.zip"], &volume, "/elsewhere").await,
        None
    );
    assert_eq!(refusal(&volume, &["/docs/box.zip/a.txt"], &volume, "/docs").await, None);
    assert_eq!(
        refusal(&volume, &["/docs/box.zip/box.zip"], &other_drive, "/docs").await,
        None
    );
}

#[tokio::test]
async fn an_entry_of_a_nested_archive_is_refused_onto_the_outer_archive() {
    let (_, volume) = archive_reader(&["/docs/outer.zip/inner.zip/outer.zip"]).await;
    assert_eq!(
        refusal(&volume, &["/docs/outer.zip/inner.zip/outer.zip"], &volume, "/docs").await,
        Some((
            "/docs/outer.zip/inner.zip/outer.zip".to_owned(),
            "/docs/outer.zip".to_owned()
        ))
    );
}
