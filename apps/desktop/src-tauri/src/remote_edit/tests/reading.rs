//! Which files open at all: only those where somebody else's save would show.

use std::sync::Arc;

use cmdr_fs::app_path;
use cmdr_fs::app_path::AppPath;
use cmdr_fs::entry::FileEntry;
use cmdr_fs::volume::{InMemoryVolume, Volume};
use tokio_util::sync::CancellationToken;

use super::super::server::{ServerPlace, read};
use super::super::wire::RemoteEditNotOpened;
use super::rig::{Rig, server_id};
use crate::file_system::default_app::OpenPathError;

/// A camera that dates nothing: a save of the same size on it would go unseen.
async fn assert_stays_closed(name: &str, path: &AppPath) {
    let rig = Rig::new().await;
    let mut undated = FileEntry::from_listed_text(name, &format!("/{name}"), false, false).expect("a row");
    undated.size = Some(3);
    let camera: Arc<dyn Volume> = Arc::new(InMemoryVolume::with_entries("Camera", vec![undated]));
    let place = ServerPlace {
        known: None,
        outside: rig.world.clone(),
        volume_id: server_id(),
        path: path.to_owned(),
        drive: camera,
    };
    let into = rig.dir.join("incoming");

    let read = read(&place, Some(&into), &CancellationToken::new(), Arc::new(|_, _| {})).await;

    let Err(Some(RemoteEditNotOpened::App { error })) = read else {
        panic!("{read:?}");
    };
    assert!(matches!(error, OpenPathError::NotOnThisMac), "{error:?}");
    assert!(!into.exists());
}

#[tokio::test]
async fn a_file_without_a_date_isnt_opened_for_editing() {
    assert_stays_closed("a.txt", app_path!("/a.txt")).await;
}

/// Its checksum would tell on the file, but the save swaps the zip, and nothing tells on that.
#[tokio::test]
async fn a_file_in_a_zip_without_a_date_isnt_either() {
    assert_stays_closed("a.zip", app_path!("/a.zip/b.txt")).await;
}
