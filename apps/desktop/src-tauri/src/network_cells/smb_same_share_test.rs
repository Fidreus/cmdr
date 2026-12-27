//! A server that restarts in the middle of an operation and answers before its disks are up: the
//! share is there again, and it's an empty folder. Whichever way the connection comes back, the
//! operation waits until the share is provably the one it started on (#2582).
//!
//! The setup is `smb_switched_off_test.rs`'s. What a comparison weighs is `smb_top_folder.rs`'s.

use super::*;
use cmdr_archive::{ArchiveFormat, ArchiveVolume};
use cmdr_fs::volume::host::same_place::PlaceNow;
use cmdr_operation_log::types::OperationId;
use cmdr_operations::{OriginalLook, SaveBack, SaveOutcome};

/// A share with something on it, which is what tells it from another.
async fn share_with_a_folder(label: &str) -> Share {
    let server = MemorySmbServer::start(&[DOCS]).await;
    server.identify_as(0x2582);
    server.put_folder(DOCS, "reports");
    let share = Share::mounted_from(label, server).await;
    looked_at(&share, 0).await;
    share
}

/// Waits until Cmdr has listed the share's top folder once more than `before`.
async fn looked_at(share: &Share, before: usize) {
    wait_until_async(WAIT, "a look at the top folder", || {
        share.server.top_listings() > before
    })
    .await;
}

/// Moves `names` from this computer into the share's top folder.
async fn move_onto(
    share: &Share,
    local: &Local,
    names: &[&str],
    events: &Arc<CollectorEventSink>,
    engine: &Operations,
) -> OperationId {
    let started = engine
        .start_volume_move(
            Arc::clone(events) as Arc<dyn OperationEventSink>,
            test_volume_id(&local.id),
            names.iter().map(|name| app_path_of(&local.dir.join(name))).collect(),
            test_volume_id(&share.id),
            share.direct.root().wire().into_owned(),
            VolumeCopyConfig::default(),
            Initiator::User,
            None,
        )
        .await
        .expect("it starts");
    OperationId::from_wire(&started.operation_id)
}

/// Waits for the operation to sit on a lost connection, or to have carried on without a look.
async fn waits_or_is_over(share: &Share, events: &Arc<CollectorEventSink>) {
    wait_until_async(WAIT, "the drop to be noticed", || {
        is_over(events) || share.direct.connection_state() == Some(ConnectionState::Disconnected)
    })
    .await;
}

fn is_over(events: &CollectorEventSink) -> bool {
    !events.settled.lock_ignore_poison().is_empty()
}

/// Every connection comes back into the empty folder, and then the disks come up.
#[derive(Debug, Clone, Copy)]
enum ComesBack {
    /// The direct connection reconnects, as a pane's retry has it do.
    ByItself,
    /// macOS dropped the mount, and the person opens the share again.
    OpenedByHand,
    /// The connection came back to the real share first, and the operation carried on into it.
    /// macOS drops the dead mount only then, and the share is opened again.
    OpenedAfterALateDrop,
}

async fn a_move_loses_nothing(back: ComesBack) {
    let whole = big();
    let files: [(&str, &[u8]); 3] = [("a.txt", SMALL), ("b.bin", &whole), ("c.txt", b"third")];
    let names = files.map(|(name, _)| name);
    let share = share_with_a_folder("same-share").await;
    let local = Local::with("same-share-source", &files);
    let events = collector();
    let engine = crate::operations_host::test_engine();
    let hold = share
        .server
        .hold(HeldRequest::Write, "b.bin", 1, HoldAt::BeforeItHappens);
    move_onto(&share, &local, &names, &events, &engine).await;
    stopped_at(&hold, &events).await;

    let hold = if let ComesBack::OpenedAfterALateDrop = back {
        share.server.restart().await;
        let again = share
            .server
            .hold(HeldRequest::Write, "b.bin", 0, HoldAt::BeforeItHappens);
        drop(hold);
        // The operation often finds its own way back, before anyone sees the share lost.
        let a_pane_retries = async {
            waits_or_is_over(&share, &events).await;
            share.direct.attempt_reconnect().await.expect("it's the same share");
            std::future::pending::<()>().await;
        };
        tokio::select! {
            () = stopped_at(&again, &events) => {}
            () = a_pane_retries => {}
        }
        again
    } else {
        hold
    };
    let opened_again = !matches!(back, ComesBack::ByItself);
    if opened_again {
        the_mount_goes(&share).await;
    }
    let real = share.server.restart_serving(DOCS, share.server.empty_disk()).await;
    drop(hold);
    waits_or_is_over(&share, &events).await;
    if opened_again {
        let opened = opened_by_hand(&share).await;
        wait_until_async(WAIT, "the operation to try the share again", || {
            is_over(&events) || share.server.connections_opened() > opened
        })
        .await;
    }
    // One reconnect at a time, so this one's answer comes after the operation's own try.
    if share.direct.attempt_reconnect().await.is_ok() {
        settled(&events).await;
    }

    let over_too_early = is_over(&events);
    let wrong = share.server.restart_serving(DOCS, real).await;
    for (name, bytes) in files {
        let arrived = share.server.file(DOCS, name);
        assert!(
            local.read(name).as_deref() == Some(bytes) || arrived.as_deref() == Some(bytes),
            "{back:?}: {name} is gone"
        );
    }
    assert_eq!(wrong.paths(), Vec::<String>::new(), "{back:?}: into the wrong folder");
    assert!(
        !over_too_early,
        "{back:?}: it ended early with {:?}",
        events.errors.lock_ignore_poison()
    );

    // The disks are up. A pane's retry finds that out now, the operation's own a few seconds later.
    share
        .direct
        .attempt_reconnect()
        .await
        .expect("it's the same share again");
    settled(&events).await;
    assert!(events.errors.lock_ignore_poison().is_empty(), "{back:?}");
    for (name, bytes) in files {
        assert_eq!(
            share.server.file(DOCS, name).as_deref(),
            Some(bytes),
            "{back:?}: {name}"
        );
    }
    assert_eq!(local.named(), Vec::<String>::new(), "{back:?}: it's a move");
}

/// macOS drops the mount, as the unmount handler carries it out.
async fn the_mount_goes(share: &Share) {
    crate::network_host::network().live.registry.unregister(&share.id);
    let gone = Arc::clone(&share.direct);
    tokio::task::spawn_blocking(move || gone.on_unmount())
        .await
        .expect("it ends");
}

/// The person opens the share again: a new session under the same id. Answers how many
/// connections the server has seen once that's done.
async fn opened_by_hand(share: &Share) -> usize {
    let volume_id = test_volume_id(&share.id);
    let session = connect_smb_volume(
        DOCS,
        MountAnchor::at_share_root(app_path_of(&share.mount).wire().into_owned()),
        &volume_id,
        SmbConnectionParams::new(HOST, DOCS, share.server.port(), None, None),
        crate::network_host::network().host.clone(),
    )
    .await
    .expect("a guest gets in");
    register_session_unless_switched_off(&share.own, &volume_id, session, AskedBy::Cmdr, &[HOST], DOCS)
        .await
        .expect("both switches are on");
    wait_until_async(WAIT, "the new watcher to connect", || {
        share.server.open_connections() >= 2
    })
    .await;
    share.server.connections_opened()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_move_waits_out_an_empty_folder_its_connection_comes_back_to() {
    a_move_loses_nothing(ComesBack::ByItself).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_move_waits_out_an_empty_folder_a_person_opened_by_hand() {
    a_move_loses_nothing(ComesBack::OpenedByHand).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_move_that_carried_on_waits_out_an_empty_folder_after_a_late_drop() {
    a_move_loses_nothing(ComesBack::OpenedAfterALateDrop).await;
}

/// Nothing may ever prove the share, so Cancel is the way out.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_cancel_ends_the_wait_with_every_original_in_place() {
    let whole = big();
    let share = share_with_a_folder("same-share-cancel").await;
    let local = Local::with("same-share-cancel-source", &[("b.bin", &whole)]);
    let events = collector();
    let engine = crate::operations_host::test_engine();
    let hold = share
        .server
        .hold(HeldRequest::Write, "b.bin", 1, HoldAt::BeforeItHappens);
    let id = move_onto(&share, &local, &["b.bin"], &events, &engine).await;
    stopped_at(&hold, &events).await;
    share.server.restart_serving(DOCS, share.server.empty_disk()).await;
    drop(hold);
    waits_or_is_over(&share, &events).await;
    assert!(share.direct.attempt_reconnect().await.is_err(), "it's another share");
    assert!(!is_over(&events), "it waits");

    engine.cancel_write_operation(&id, false);
    settled(&events).await;
    assert_eq!(events.cancelled.lock_ignore_poison().len(), 1);
    assert_eq!(local.read("b.bin").as_deref(), Some(whole.as_slice()));
    assert_eq!(share.server.paths(DOCS), Vec::<String>::new());
    // Nobody needs it to be the same any more, and the pane gave up trying long ago.
    wait_until_async(WAIT, "the pane's connection to come back", || {
        share.direct.connection_state() == Some(ConnectionState::Direct)
    })
    .await;
}

/// What a person's own app saves back.
#[derive(Debug, Clone, Copy)]
enum Saves {
    /// Over the file it was made from.
    Over,
    /// As a copy beside it, which looks at nothing before it lands.
    Beside,
    /// Over a file inside a zip on the share.
    InZip,
}

const EDITED: &str = "site.conf";
const ZIP: &str = "box.zip";
const BEFORE: &[u8] = b"what was there before";

fn zip_with(bytes: &[u8]) -> Vec<u8> {
    use std::io::Write;
    let mut writer = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
    let stored = zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Stored);
    writer.start_file(EDITED, stored).expect("an entry");
    writer.write_all(bytes).expect("its bytes");
    writer.finish().expect("a zip").into_inner()
}

fn edited_in(zip: &[u8]) -> Vec<u8> {
    use std::io::Read;
    let mut zip = zip::ZipArchive::new(std::io::Cursor::new(zip)).expect("a whole zip");
    let mut bytes = Vec::new();
    let mut entry = zip.by_name(EDITED).expect("it's in there");
    entry.read_to_end(&mut bytes).expect("reads");
    bytes
}

/// A save is cut off mid-upload, and the share answers again with another disk that has files of
/// the same names. The save waits, touches nothing there, and lands once its own disk is back.
async fn a_save_stays_with_its_share(saves: Saves) {
    let edit = big();
    let zipped = zip_with(BEFORE);
    let share = share_with_a_folder("same-share-save").await;
    share.server.put_file(DOCS, EDITED, BEFORE);
    share.server.put_file(DOCS, ZIP, &zipped);
    let local = Local::with("same-share-save-source", &[("snapshot", &edit)]);
    let snapshot = local.dir.join("snapshot");
    let engine = crate::operations_host::test_engine();
    let volume_id = test_volume_id(&share.id);
    let hold = share
        .server
        .hold(HeldRequest::Write, ".cmdr-", 1, HoldAt::BeforeItHappens);

    let started = match saves {
        Saves::Beside => engine.save_beside(volume_id, share.at(EDITED), None, None, snapshot, Arc::new(|_| {})),
        Saves::Over | Saves::InZip => {
            let (path, on): (_, Arc<dyn Volume>) = match saves {
                Saves::InZip => {
                    let host = crate::network_host::network().host.clone();
                    let zip = ArchiveVolume::new_at(Arc::clone(&share.direct), share.at(ZIP), ArchiveFormat::Zip, host);
                    (share.at(&format!("{ZIP}/{EDITED}")), Arc::new(zip))
                }
                _ => (share.at(EDITED), Arc::clone(&share.direct)),
            };
            let (over, _) = OriginalLook::at(&*on, &path).await.expect("it's there");
            let save = SaveBack {
                volume_id,
                path,
                snapshot,
                over,
                place: None,
                entry: None,
            };
            engine.save_back(save, Arc::new(|_| {}))
        }
    };
    let mut ended = Box::pin(started.ended());
    tokio::select! {
        () = hold.reached() => {}
        early = &mut ended => panic!("{saves:?}: it ended before it uploaded: {early:?}"),
    }

    let real = share.server.restart_serving(DOCS, share.server.empty_disk()).await;
    share.server.put_file(DOCS, EDITED, BEFORE);
    share.server.put_file(DOCS, ZIP, &zipped);
    drop(hold);
    wait_until_async(WAIT, "the drop to be noticed", || {
        share.direct.connection_state() == Some(ConnectionState::Disconnected)
    })
    .await;
    // One reconnect at a time, so this one's answer comes after the save's own try.
    let taken_for_the_same = share.direct.attempt_reconnect().await.is_ok();
    let early = tokio::time::timeout(Duration::from_millis(500), &mut ended).await;
    let look_alike = share.server.restart_serving(DOCS, real).await;
    let mut there = look_alike.paths();
    there.retain(|path| !path.is_empty());
    there.sort();
    assert_eq!(there, [ZIP, EDITED], "{saves:?}: nothing lands beside them");
    assert_eq!(look_alike.file(EDITED).as_deref(), Some(BEFORE), "{saves:?}");
    assert_eq!(look_alike.file(ZIP), Some(zipped), "{saves:?}");
    assert!(!taken_for_the_same, "{saves:?}: it's another disk");
    assert!(early.is_err(), "{saves:?}: it ended early with {early:?}");

    share
        .direct
        .attempt_reconnect()
        .await
        .expect("it's the same share again");
    let outcome = tokio::time::timeout(WAIT, ended).await.expect("it ends");
    assert!(
        matches!(outcome, Some(SaveOutcome::Landed(_))),
        "{saves:?}: {outcome:?}"
    );
    let landed = match saves {
        Saves::Over => share.server.file(DOCS, EDITED).expect("it's there"),
        Saves::Beside => share.server.file(DOCS, "site (my edit).conf").expect("it's there"),
        Saves::InZip => edited_in(&share.server.file(DOCS, ZIP).expect("it's there")),
    };
    assert!(landed == edit, "{saves:?}: another version landed");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_save_over_a_file_never_lands_on_a_look_alike_share() {
    a_save_stays_with_its_share(Saves::Over).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_copy_of_an_edit_never_lands_on_a_look_alike_share() {
    a_save_stays_with_its_share(Saves::Beside).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_save_into_a_zip_never_lands_on_a_look_alike_share() {
    a_save_stays_with_its_share(Saves::InZip).await;
}

/// Nothing holds the share between two saves, so the pane's reconnect takes whatever answers. The
/// file there has the very size and date the save goes by.
async fn a_save_after_the_swap_stays_with_its_share(saves: Saves) {
    let share = share_with_a_folder("same-share-between").await;
    share.server.put_file(DOCS, EDITED, BEFORE);
    let local = Local::with("same-share-between-source", &[("snapshot", b"edited")]);
    let engine = crate::operations_host::test_engine();
    let Ok(PlaceNow::Same(place)) = share.direct.place_now(None).await else {
        panic!("a share tells");
    };
    let (over, _) = OriginalLook::at(&*share.direct, &share.at(EDITED))
        .await
        .expect("it's there");
    let save = || {
        let (volume_id, snapshot) = (test_volume_id(&share.id), local.dir.join("snapshot"));
        let place = Some(place.clone());
        match saves {
            Saves::Beside => engine.save_beside(volume_id, share.at(EDITED), None, place, snapshot, Arc::new(|_| {})),
            Saves::Over | Saves::InZip => {
                let path = share.at(EDITED);
                let save = SaveBack {
                    volume_id,
                    path,
                    snapshot,
                    over,
                    place,
                    entry: None,
                };
                engine.save_back(save, Arc::new(|_| {}))
            }
        }
    };

    let real = share.server.restart_serving(DOCS, share.server.empty_disk()).await;
    share.server.put_file(DOCS, EDITED, BEFORE);
    let _ = share.direct.get_metadata(&share.at(EDITED)).await; // finds out
    let _ = share.direct.attempt_reconnect().await;
    let outcome = save().ended().await;
    assert!(
        matches!(outcome, Some(SaveOutcome::ServerAway)),
        "{saves:?}: {outcome:?}"
    );
    let look_alike = share.server.restart_serving(DOCS, real).await;
    assert_eq!(look_alike.file(EDITED).as_deref(), Some(BEFORE), "{saves:?}");
    assert_eq!(
        look_alike.paths().iter().filter(|path| !path.is_empty()).count(),
        1,
        "{saves:?}"
    );

    let _ = share.direct.get_metadata(&share.at(EDITED)).await;
    let _ = share.direct.attempt_reconnect().await;
    let outcome = save().ended().await;
    assert!(
        matches!(outcome, Some(SaveOutcome::Landed(_))),
        "{saves:?}: {outcome:?}"
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_save_never_goes_to_a_share_that_took_its_ones_name_since_the_last() {
    a_save_after_the_swap_stays_with_its_share(Saves::Over).await;
    a_save_after_the_swap_stays_with_its_share(Saves::Beside).await;
}
