//! The dial's export/folder split against `fake_nfs.rs`, for the paths no
//! listed export holds by its text (getcmdr/cmdr#1646): QTS lists `/naspi` for
//! the `/share/ZFS18_DATA/naspi` its `/etc/exports` names, and knfsd mounts a
//! path through a symlink. The server's root handles decide which listed export
//! such a path names, and the place keeps the listed spelling.

use tokio_util::sync::CancellationToken;

use super::fake_nfs::FakeNfs;
use crate::dial::{self, DialOptions, MountedExport};
use crate::errors::NfsConnectError;
use crate::params::NfsIdentity;

const MNT: u32 = 1;
const UMNT: u32 = 3;

async fn mount(fake: &FakeNfs, typed: &str) -> Result<MountedExport, NfsConnectError> {
    dial::mount(
        &fake.server(),
        typed,
        &NfsIdentity::new(1000, 1000),
        &DialOptions::PRODUCTION,
        &CancellationToken::new(),
    )
    .await
}

fn seeded() -> FakeNfs {
    let fake = FakeNfs::new();
    fake.add_dir("/photos");
    fake.add_dir("/photos/2024");
    fake.add_file("/photos/2024/beach.txt", b"sand");
    fake
}

fn sent(fake: &FakeNfs, procedure: u32) -> Vec<String> {
    fake.mount_calls()
        .into_iter()
        .filter(|(called, _)| *called == procedure)
        .map(|(_, path)| path)
        .collect()
}

#[tokio::test]
async fn the_servers_own_spelling_of_a_listed_export_lands_on_the_listed_one() {
    let fake = seeded();
    fake.mount_alias("/share/ZFS18_DATA/export", "/");
    let fake = FakeNfs::start_with(fake).await;

    let mounted = mount(&fake, "/share/ZFS18_DATA/export/photos/2024").await.unwrap();

    assert_eq!(
        mounted.export, "/export",
        "the listed spelling, so one place has one id"
    );
    assert_eq!(mounted.folder.as_deref(), Some("/photos/2024"));
    let listing = mounted.nfs.list_dir(&mounted.root, 64 * 1024, |_| {}).await;
    assert!(listing.is_ok(), "the kept root is the export's own");
    // Every spelling the walk mounted on the way is handed back.
    assert_eq!(
        sent(&fake, UMNT),
        vec![
            "/share/ZFS18_DATA/export/photos/2024",
            "/share/ZFS18_DATA/export/photos",
            "/share/ZFS18_DATA/export",
        ]
    );
}

#[tokio::test]
async fn among_several_and_nested_exports_the_longest_one_the_path_names_wins() {
    let fake = seeded();
    fake.add_dir("/other");
    fake.export_also("/other", "/other");
    fake.export_also("/export/photos", "/photos");
    fake.mount_alias("/long", "/");
    let fake = FakeNfs::start_with(fake).await;

    let mounted = mount(&fake, "/long/photos/2024").await.unwrap();

    assert_eq!(mounted.export, "/export/photos");
    assert_eq!(mounted.folder.as_deref(), Some("/2024"));
    let umounted = sent(&fake, UMNT);
    assert!(umounted.contains(&"/export".to_string()), "{umounted:?}");
    assert!(umounted.contains(&"/other".to_string()), "{umounted:?}");
    assert!(
        !umounted.contains(&"/export/photos".to_string()),
        "the kept one stays mounted"
    );
}

#[tokio::test]
async fn a_path_that_mounts_but_is_no_listed_exports_root_is_still_export_not_found() {
    // A subfolder mounted under an unlisted spelling would mint a second place
    // for files one listed export already holds.
    let fake = seeded();
    fake.mount_alias("/hidden", "/photos/2024");
    let fake = FakeNfs::start_with(fake).await;

    let err = mount(&fake, "/hidden").await.err().unwrap();

    assert!(matches!(err, NfsConnectError::ExportNotFound), "{err:?}");
    assert!(sent(&fake, UMNT).contains(&"/hidden".to_string()));
}

#[tokio::test]
async fn an_ordinary_miss_asks_nothing_of_the_listed_exports() {
    let fake = FakeNfs::start_with(seeded()).await;

    let err = mount(&fake, "/nope/deeper").await.err().unwrap();

    assert!(matches!(err, NfsConnectError::ExportNotFound), "{err:?}");
    assert_eq!(sent(&fake, MNT), vec!["/nope/deeper", "/nope", "/"]);
    assert!(sent(&fake, UMNT).is_empty());
}

#[tokio::test]
async fn a_server_that_lists_nothing_answers_export_not_found_without_a_walk() {
    let fake = seeded();
    fake.list_nothing(true);
    fake.mount_alias("/share/ZFS18_DATA/export", "/");
    let fake = FakeNfs::start_with(fake).await;

    let err = mount(&fake, "/share/ZFS18_DATA/export").await.err().unwrap();

    assert!(matches!(err, NfsConnectError::ExportNotFound), "{err:?}");
    assert!(fake.mount_calls().is_empty(), "{:?}", fake.mount_calls());
}
