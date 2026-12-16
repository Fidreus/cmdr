use super::*;
use cmdr_fs::app_path;
/// [`reject_if_routed_over_a_parent`] for one native path, as a start's typed one.
pub(super) fn routed_refusal(path: &std::path::Path, side: ReadOnlySide) -> Result<(), WriteOperationError> {
    reject_if_routed_over_a_parent(std::iter::once(&cmdr_operations::testing::app_path_of(path)), side)
}

#[test]
fn reject_if_routed_over_a_parent_flags_a_path_inside_a_zip() {
    let dir = tempfile::tempdir().expect("tempdir");
    let zip = dir.path().join("bundle.zip");
    // A zip start-of-file signature is enough for the boundary magic check.
    std::fs::write(&zip, b"PK\x03\x04rest").expect("write zip magic");

    // A path INSIDE the archive is refused with a typed read-only error...
    let inner = zip.join("inner.txt");
    let err = routed_refusal(&inner, ReadOnlySide::Source).expect_err("archive-inner path must be refused");
    assert!(
        matches!(err, WriteOperationError::ReadOnlyDevice { .. }),
        "expected ReadOnlyDevice, got {err:?}"
    );

    // ...while a plain local sibling passes (proves the guard, not a blanket reject).
    let plain = dir.path().join("plain.txt");
    assert!(routed_refusal(&plain, ReadOnlySide::Source).is_ok());

    // ...AND the `.zip` FILE ITSELF passes: copying/moving/deleting/trashing a
    // zip file is a normal file op, not a write INSIDE the archive.
    assert!(
        routed_refusal(&zip, ReadOnlySide::Source).is_ok(),
        "the .zip file itself must not be refused"
    );
}

/// The git half of the same guard, and the toggle that switches it off: with
/// the portal on, `.git/branches/…` has no file for `std::fs` to move; with it
/// off, the same path is whatever is on disk and stays an ordinary local write.
#[test]
fn reject_if_routed_over_a_parent_flags_a_snapshot_path_only_while_the_portal_is_on() {
    use crate::file_system::git;
    use cmdr_git::test_fixtures::{Fixture, cleanup, temp_dir};

    let dir = temp_dir("write_ops_guard", "snapshot");
    let mut fixture = Fixture::init(dir.clone());
    fixture.commit_file("README.md", b"hello\n", "initial");
    let snapshot = dir.join(".git/branches/main/README.md");

    git::wiring::set_virtual_portal_enabled(true);
    let err = routed_refusal(&snapshot, ReadOnlySide::Source).expect_err("a snapshot path must be refused");
    assert!(
        matches!(err, WriteOperationError::ReadOnlyDevice { .. }),
        "expected ReadOnlyDevice, got {err:?}"
    );

    // The real files under `.git/` are the parent volume's, always writable.
    assert!(routed_refusal(&dir.join(".git/config"), ReadOnlySide::Source).is_ok());

    git::wiring::set_virtual_portal_enabled(false);
    assert!(
        routed_refusal(&snapshot, ReadOnlySide::Source).is_ok(),
        "with the portal off there is no route to protect"
    );
    git::wiring::set_virtual_portal_enabled(true);

    cleanup(&dir);
}

#[tokio::test]
async fn scan_preview_routes_an_archive_source_to_the_archive_volume() {
    use crate::file_system::volume::InMemoryVolume;
    use crate::file_system::volume::manager::test_support::TestVolumeRegistration;

    let dir = crate::test_support::AppTestDir::new("scan_preview_route");
    std::fs::write(dir.native().join("bundle.zip"), b"PK\x03\x04rest").expect("write zip magic");
    let sent = |name: &str| format!("{}/{name}", dir.app_path().wire()); // a row's text, `C:/…` on Windows

    // resolve needs the parent drive registered to build the ArchiveVolume.
    // The `.zip` is a real temp file, so the parent is LOCAL (std::fs confirm).
    // The guard puts the previous `"root"` back on drop: under plain
    // `cargo test` this global is shared, and a leftover `InMemoryVolume`
    // here fails every real-FS create/paste test that resolves `None` to it.
    let _root = TestVolumeRegistration::install("root", Arc::new(InMemoryVolume::new("Root").with_local_fs_access()));

    // An archive-inner source resolves to the ArchiveVolume (its root() is the
    // `.zip`), so the preview scans INSIDE the zip instead of via `std::fs`
    // (which would find 0 files and stall extract-out).
    let inner = wire_path::start_path(&sent("bundle.zip/inner.txt")).expect("a row's path");
    let source = scan_preview_source_volume("root", Some(&inner))
        .await
        .expect("an archive source is never refused")
        .expect("archive source volume");
    assert_eq!(source.root().wire(), sent("bundle.zip"));

    // A plain local source stays `None` — the `std::fs` fast path.
    let plain = wire_path::start_path(&sent("plain.txt")).expect("a row's path");
    assert!(matches!(
        scan_preview_source_volume("root", Some(&plain)).await,
        Ok(None)
    ));
}

/// A share that holds new folders and files for `delay`, with `/docs/taken`
/// already there, registered under `volume_id`.
async fn register_slowly_creating_volume(volume_id: &str, delay: Duration) {
    use crate::file_system::volume::InMemoryVolume;
    use crate::test_support::SlowVolume;

    let inner = InMemoryVolume::new("Slow NAS");
    inner.create_directory(app_path!("/docs")).await.unwrap();
    inner.create_directory(app_path!("/docs/taken")).await.unwrap();
    get_volume_manager().register_if_absent(volume_id, Arc::new(SlowVolume::creating_slowly(inner, delay)));
}

/// An `on_settled` that hands the event to the test, and its receiver.
fn settle_channel() -> (
    impl FnOnce(MutationSettled) + Send + 'static,
    tokio::sync::oneshot::Receiver<MutationSettled>,
) {
    let (tx, rx) = tokio::sync::oneshot::channel();
    (
        move |settled| {
            let _ = tx.send(settled);
        },
        rx,
    )
}

/// ERR-AREUV: a new folder on a busy share took 7–12 s, the dialog said it
/// timed out, and then the folder appeared. Past the deadline the reply is
/// "still running" and the settle says it landed.
#[tokio::test(start_paused = true)]
async fn a_slow_new_folder_replies_still_running_then_settles_landed() {
    use cmdr_operations::testing::MutationSettledOutcome;

    let volume_id = "smb-slow-mkdir-test";
    register_slowly_creating_volume(volume_id, Duration::from_secs(7)).await;
    let (on_settled, rx) = settle_channel();

    let reply = create_directory_replying(
        Some(volume_id.to_string()),
        "/docs".to_string(),
        "photos".to_string(),
        Initiator::User,
        on_settled,
    )
    .await;

    let Ok(MutationReply::StillRunning { pending_id, .. }) = reply else {
        panic!("a 7 s create is still running at the deadline, not refused: {reply:?}");
    };
    let settled = rx.await.expect("the create settles");
    assert_eq!(settled.pending_id, pending_id);
    assert!(matches!(settled.outcome, MutationSettledOutcome::Landed), "{settled:?}");
    let volume = get_volume_manager().get(volume_id).expect("registered");
    assert!(volume.exists(app_path!("/docs/photos")).await);
}

/// The other end a slow create can reach: the volume refuses once it answers,
/// and the settle carries that refusal typed, as an in-time reply would.
#[tokio::test(start_paused = true)]
async fn a_slow_new_file_the_volume_refuses_settles_with_the_typed_reason() {
    use cmdr_operations::testing::MutationSettledOutcome;

    let volume_id = "smb-slow-mkfile-refused-test";
    register_slowly_creating_volume(volume_id, Duration::from_secs(7)).await;
    let (on_settled, rx) = settle_channel();

    let reply = create_file_replying(
        Some(volume_id.to_string()),
        "/docs".to_string(),
        "taken".to_string(),
        Initiator::User,
        on_settled,
    )
    .await;

    assert!(matches!(reply, Ok(MutationReply::StillRunning { .. })), "{reply:?}");
    let settled = rx.await.expect("the create settles");
    assert!(
        matches!(
            &settled.outcome,
            MutationSettledOutcome::Refused {
                error: MutationError::AlreadyExists { name }
            } if name == "taken"
        ),
        "{settled:?}"
    );
}

/// A healthy create answers inside the deadline, and nothing settles later.
#[tokio::test(start_paused = true)]
async fn a_quick_new_folder_replies_done() {
    let volume_id = "smb-quick-mkdir-test";
    register_slowly_creating_volume(volume_id, Duration::from_millis(200)).await;
    let (on_settled, rx) = settle_channel();

    let reply = create_directory_replying(
        Some(volume_id.to_string()),
        "/docs".to_string(),
        "quick".to_string(),
        Initiator::User,
        on_settled,
    )
    .await;

    assert_eq!(reply.ok(), Some(MutationReply::Done));
    assert!(rx.await.is_err(), "an in-time reply never settles");
}

/// A phone unplugged under a search-results pane leaves an id no volume
/// answers for. The preview refuses it with a typed reason, ❌ never falls
/// back to walking `adb://…` on the Mac: that walk can only fail, and the
/// dialog would offer a Retry that never works.
#[tokio::test]
async fn scan_preview_refuses_a_source_volume_nothing_answers_for() {
    let source = app_path!("/sdcard/DCIM/Camera/a.jpg").to_owned();
    let refused = scan_preview_source_volume("an-unplugged-phone", Some(&source)).await;
    assert!(
        matches!(&refused, Err(ScanPreviewRefusal::SourceNotConnected { volume_id }) if volume_id == "an-unplugged-phone"),
        "an unknown source volume is refused, not walked locally; got {:?}",
        refused.as_ref().map(Option::is_some)
    );
}
