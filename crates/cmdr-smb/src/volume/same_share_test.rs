//! A share that answers again with another folder behind it, against the in-memory server. What
//! that means for a move is the app's `network_cells/smb_same_share_test.rs`, and what counts as
//! the same is `cmdr-network`'s `smb_same_share.rs`; the judge here goes by the numbers alone.

use super::super::test_support::*;
use super::super::testing::memory_server::MemorySmbServer;
use super::super::{SmbConnectionParams, SmbVolume, connect_smb_volume};
use cmdr_fs::app_path::{AppPathBuf, PathFlavor};
use cmdr_fs::testing::wait_until_async;
use cmdr_fs::volume::ConnectionState as Seen;
use cmdr_fs::volume::host::same_place::{PlaceLook, PlaceNow, SamePlace};

const WAIT: Duration = Duration::from_secs(10);
const DOCS: &str = "docs";

struct ByNumbers;

impl SamePlace for ByNumbers {
    fn is_the_same(&self, was: &PlaceLook, now: &PlaceLook) -> bool {
        let kept = |(name, number)| now.entries.get(name) == Some(number);
        was.own.is_some() && was.own == now.own && was.entries.iter().any(kept)
    }
}

fn at(path: &str) -> AppPathBuf {
    AppPathBuf::parse(&format!("/Volumes/docs/{path}"), PathFlavor::Posix).expect("a test path")
}

async fn docs_with(folders: &[&str]) -> (MemorySmbServer, SmbVolume) {
    docs_on(MemorySmbServer::start(&[DOCS]).await, folders).await
}

async fn docs_on(server: MemorySmbServer, folders: &[&str]) -> (MemorySmbServer, SmbVolume) {
    for folder in folders {
        server.put_folder(DOCS, folder);
    }
    let share = connect_smb_volume(
        DOCS,
        MountAnchor::at_share_root("/Volumes/docs"),
        &cmdr_fs::testing::test_volume_id(&format!("same-share-{}", server.port())),
        SmbConnectionParams::new("127.0.0.1", DOCS, server.port(), None, None),
        VolumeHost::builder().same_place(Arc::new(ByNumbers)).build(),
    )
    .await
    .expect("a guest gets in");
    knows(&share, folders).await;
    (server, share)
}

/// Waits until the last look found exactly `names`.
async fn knows(share: &SmbVolume, names: &[&str]) {
    wait_until_async(WAIT, "a look at the share", || {
        share.inner.known_names_for_test().is_some_and(|mut known| {
            known.sort();
            known == names
        })
    })
    .await;
}

/// Every connection ended with a restart, so the next call finds out: it comes back in place, or
/// the share is lost.
async fn finds_out(share: &SmbVolume) {
    let _ = share.get_metadata(&at("anything")).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_held_share_comes_back_only_as_itself_and_is_tried_again() {
    let (server, share) = docs_with(&["reports"]).await;
    let _held = share.hold_same_place().expect("a share tells");
    let real = server.restart_serving(DOCS, server.empty_disk()).await;
    finds_out(&share).await;
    for _ in 0..2 {
        let back = share.attempt_reconnect().await;
        assert!(matches!(back, Err(VolumeError::DeviceDisconnected(_))), "{back:?}");
        assert_eq!(share.connection_state(), Some(Seen::Disconnected));
    }
    server.restart_serving(DOCS, real).await;
    share.attempt_reconnect().await.expect("its disks are up");
    assert_eq!(share.connection_state(), Some(Seen::Direct));
}

/// The person's pane shows whatever is there, and an operation started then starts on that.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_share_nobody_holds_comes_back_as_whatever_it_is() {
    let (server, share) = docs_with(&["reports"]).await;
    let looks = server.top_listings() + 1;
    drop(share.hold_same_place());
    wait_until_async(WAIT, "the hold's own look", || server.top_listings() == looks).await;
    server.restart_serving(DOCS, server.empty_disk()).await;
    finds_out(&share).await;
    share.attempt_reconnect().await.expect("nobody asked");
    knows(&share, &[]).await;
    assert_eq!(server.top_listings(), looks + 1, "one look, for the next operation");
}

/// The connection drops with nobody waiting on it, so the next write is what finds out. A small
/// file goes straight to its final name, over the transfer session.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn no_transfer_session_opens_onto_another_share() {
    let (server, share) = docs_with(&["reports"]).await;
    let _held = share.hold_same_place();
    let real = server.restart_serving(DOCS, server.empty_disk()).await;
    assert!(
        share.transfer_lease().await.is_err(),
        "the main session doesn't come back either"
    );
    assert!(share.create_file(&at("a.txt"), b"a").await.is_err());
    let wrong = server.restart_serving(DOCS, real).await;
    assert_eq!(wrong.paths(), Vec::<String>::new());
    share.attempt_reconnect().await.expect("its disks are up");
    share.transfer_lease().await.expect("and transfers go on");
}

/// An empty share proves nothing by itself, so what the operation puts there has to.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_empty_share_is_told_by_what_the_operation_put_there() {
    let (server, share) = docs_with(&[]).await;
    let _held = share.hold_same_place();
    share.create_file(&at("a.txt"), b"a").await.expect("creates");
    knows(&share, &["a.txt"]).await;
    server.restart().await;
    finds_out(&share).await;
    share.attempt_reconnect().await.expect("it's the same share");
}

/// Everything known by name gets a new number, as an Overwrite gives it.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn what_the_operation_replaces_never_makes_it_another_share() {
    let (server, share) = docs_with(&["a.txt", "b.txt"]).await;
    let _held = share.hold_same_place();
    for name in ["a.txt", "b.txt"] {
        share.create_file(&at("new"), b"new").await.expect("creates");
        share.delete(&at(name)).await.expect("deletes");
        share
            .rename(&at("new"), &at(name), true)
            .await
            .expect("takes its place");
    }
    knows(&share, &["a.txt", "b.txt"]).await;
    server.restart().await;
    finds_out(&share).await;
    share.attempt_reconnect().await.expect("it's the same share");
}

/// The pane gave up long before the operation did, so nobody else would try again.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_share_turned_away_for_an_operation_comes_back_once_the_last_one_lets_go() {
    let (server, share) = docs_with(&["reports"]).await;
    let (first, second) = (share.hold_same_place(), share.hold_same_place());
    server.restart_serving(DOCS, server.empty_disk()).await;
    finds_out(&share).await;
    assert!(share.attempt_reconnect().await.is_err(), "it's another folder");
    drop(first);
    assert!(share.attempt_reconnect().await.is_err(), "one still needs it");
    drop(second);
    wait_until_async(WAIT, "the share to come back", || {
        share.connection_state() == Some(Seen::Direct)
    })
    .await;
}

/// Windows lists no `.` at the top of a volume, and that's where the share's own number comes from.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_share_of_a_whole_windows_drive_comes_back_as_itself() {
    let server = MemorySmbServer::start(&[DOCS]).await;
    server.share_whole_drives();
    let (server, share) = docs_on(server, &["reports"]).await;
    let _held = share.hold_same_place();
    server.restart().await;
    finds_out(&share).await;
    share.attempt_reconnect().await.expect("it's the same share");
}

/// People go on working in a share during a long operation. Here everything it had at the start
/// is moved on, and new files came.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_folder_whose_files_all_changed_meanwhile_is_still_the_same_share() {
    use smb2::{FileNotifyAction, FileNotifyEvent};
    let (server, share) = docs_with(&["scan-1", "scan-2"]).await;
    let _held = share.hold_same_place();
    knows(&share, &["scan-1", "scan-2"]).await;

    let colleague = connect_smb_volume(
        DOCS,
        MountAnchor::at_share_root("/Volumes/docs"),
        &cmdr_fs::testing::test_volume_id("same-share-colleague"),
        SmbConnectionParams::new("127.0.0.1", DOCS, server.port(), None, None),
        VolumeHost::detached(),
    )
    .await
    .expect("a guest gets in");
    for scan in ["scan-1", "scan-2"] {
        colleague.delete(&at(scan)).await.expect("deletes");
    }
    server.put_folder(DOCS, "scan-3");
    // What the watcher hears, which the in-memory server doesn't tell.
    let events = [
        (FileNotifyAction::Removed, "scan-1"),
        (FileNotifyAction::Removed, "scan-2"),
        (FileNotifyAction::Added, "scan-3"),
    ]
    .map(|(action, name)| FileNotifyEvent {
        action,
        filename: name.to_string(),
    });
    let handle = share.inner.self_handle();
    let feed = super::super::watcher::EventFeed {
        host: &share.inner.host,
        volume_id: &share.inner.volume_id,
        share: &handle,
        mount_path: &share.inner.active_mount_path,
        root: "",
        label: DOCS,
    };
    feed.collect(&events, &feed.anchor(), &mut std::collections::HashMap::new());

    knows(&share, &["scan-3"]).await;
    server.restart().await;
    finds_out(&share).await;
    share.attempt_reconnect().await.expect("it's the same share");
}

/// A folder reads as modified with every file that lands in it, and it may be the one name there
/// is to tell the share by.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_modified_folder_stays_known() {
    let (server, share) = docs_with(&["reports"]).await;
    let looks = server.top_listings() + 1;
    let _held = share.hold_same_place();
    wait_until_async(WAIT, "the hold's own look", || server.top_listings() == looks).await;
    knows(&share, &["reports"]).await;
    share
        .inner
        .heard_of_a_change(smb2::FileNotifyAction::Modified, "reports");
    assert_eq!(share.inner.known_names_for_test(), Some(vec!["reports".to_string()]));
    assert_eq!(server.top_listings(), looks);
}

/// One opened before the disks were up leads to the empty folder for as long as it lives, and an
/// operation that starts meanwhile would write there.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_reconnect_nobody_held_closes_the_transfer_session_too() {
    let (server, share) = docs_with(&["reports"]).await;
    drop(share.transfer_lease().await.expect("opens one"));
    assert!(share.inner.transfer.is_up());
    server.restart().await;
    finds_out(&share).await;
    share.attempt_reconnect().await.expect("nobody asked");
    assert!(!share.inner.transfer.is_up());
}

/// Nobody holds it between an edited file's saves, so a reconnect goes wherever the share leads. The
/// next save asks.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_share_says_whether_it_still_leads_where_it_did() {
    let (server, share) = docs_with(&["reports", "site.conf"]).await;
    let first = share.place_now(None).await;
    let Ok(PlaceNow::Same(was)) = first else {
        panic!("a share tells: {first:?}");
    };
    // Every name replaced: over the same connection it's the same share all the same.
    for name in ["reports", "site.conf"] {
        share.delete(&at(name)).await.expect("deletes");
        server.put_folder(DOCS, name);
    }
    let Ok(PlaceNow::Same(was)) = share.place_now(Some(&was)).await else {
        panic!("the connection never went");
    };

    let real = server.restart_serving(DOCS, server.empty_disk()).await;
    for name in ["reports", "site.conf"] {
        server.put_folder(DOCS, name);
    }
    finds_out(&share).await;
    let _ = share.attempt_reconnect().await;
    let other = share.place_now(Some(&was)).await;
    assert!(matches!(other, Ok(PlaceNow::Another(Some(_)))), "{other:?}");

    server.restart_serving(DOCS, real).await;
    finds_out(&share).await;
    let _ = share.attempt_reconnect().await;
    let back = share.place_now(Some(&was)).await;
    assert!(matches!(back, Ok(PlaceNow::Same(_))), "{back:?}");
}
