//! Which files open at all: only those where somebody else's save would show.

use std::sync::Arc;

use cmdr_fs::app_path;
use cmdr_fs::app_path::AppPath;
use cmdr_fs::entry::FileEntry;
use cmdr_fs::volume::{InMemoryVolume, Volume};
use cmdr_remote_edit::{SessionId, SessionStore};

use super::super::server::{ServerPlace, SessionEnd, read};
use super::super::wire::RemoteEditNotOpened;
use super::rig::{Rig, server_id};
use crate::file_system::default_app::OpenPathError;
use crate::test_support::TestDir;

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

    let read = read(&place, Some(&into), &SessionEnd::default(), Arc::new(|_, _| {})).await;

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

/// Canceling doesn't stop a download on the spot. One that made its file while the session's folder went
/// kept the folder until the next launch, and "Delete all Cmdr data" was refused over it.
#[test]
fn a_canceled_download_never_keeps_its_folder() {
    let dir = TestDir::new("remote-edit-late-file");
    let store = SessionStore::new(dir.join("sessions")).expect("a store");
    for round in 0..300 {
        let id = SessionId::fresh();
        store.create(&id).expect("a folder");
        let (end, into) = (SessionEnd::default(), store.incoming_path(&id));
        let start = Arc::new(std::sync::Barrier::new(2));
        let download = std::thread::spawn({
            let (end, start) = (end.clone(), Arc::clone(&start));
            move || {
                start.wait();
                // Somewhere else in the removal each time.
                let from = std::time::Instant::now();
                while from.elapsed() < std::time::Duration::from_micros(round % 250) {
                    std::hint::spin_loop();
                }
                end.new_file(&into).map(drop)
            }
        });
        start.wait();
        end.reached();
        store.discard(&id).unwrap_or_else(|e| panic!("round {round}: {e}"));
        let _ = download.join().expect("no panic"); // made in time and removed, or never made
        assert_eq!(SessionStore::folders_left(store.root()).ok(), Some(0), "round {round}");
    }
}
