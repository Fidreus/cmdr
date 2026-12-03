//! A server-side copy between two shares of one server (#1550): which pairs
//! qualify, the refusals that send the file to streaming, and, on the
//! many-shares fixture, a copy that sends no file bytes through the client.
//!
//! The `smb_integration_*` cells need the Docker SMB containers
//! (`apps/desktop/test/smb-servers/start.sh`, the `smb-consumer-50shares`
//! container) and run under
//! `cargo nextest run -p cmdr-smb --run-ignored only -E 'test(smb_integration_copy_across)'`.
//! Every cell works in unique directories of its own on `share_01` and
//! `share_02`, so parallel cells never touch each other's files.

use super::super::SmbConnectionParams;
use super::super::SmbVolume;
use super::super::state::RanOn;
use super::super::test_support::*;
use super::COPY_SLICE_BYTES;
use cmdr_fs::volume::{InMemoryVolume, ServerCopyProgress, WriteMode};
use std::ops::ControlFlow;
use std::pin::Pin;
use std::sync::atomic::AtomicUsize;

/// Two whole slices and a short tail, as `copy_test.rs` sizes its payload.
const PAYLOAD: usize = 2 * COPY_SLICE_BYTES as usize + 12_345;

/// What a copy that stays on the server may cost on the wire, both ways and on
/// both volumes: control frames only. A streamed copy of [`PAYLOAD`] moves it
/// twice (down and back up), over 60 times this.
const CONTROL_FRAMES_BUDGET: u64 = 512 * 1024;

fn payload(len: usize) -> Vec<u8> {
    (0..len).map(|i| (i % 251) as u8 ^ (i / 65_536) as u8).collect()
}

fn params(server: &str, share: &str, port: u16, username: Option<&str>) -> SmbConnectionParams {
    SmbConnectionParams::new(server, share, port, username, None)
}

/// A `ServerCopyProgress` that stops at its `stop_at`th checkpoint.
struct StopAt {
    checkpoints: AtomicUsize,
    stop_at: usize,
}

impl StopAt {
    fn never() -> Self {
        Self {
            checkpoints: AtomicUsize::new(0),
            stop_at: usize::MAX,
        }
    }
}

impl ServerCopyProgress for StopAt {
    fn advanced(&self, _done: u64, _total: u64) -> ControlFlow<()> {
        ControlFlow::Continue(())
    }

    fn checkpoint(&self) -> Pin<Box<dyn Future<Output = ControlFlow<()>> + Send + '_>> {
        Box::pin(async move {
            let seen = self.checkpoints.fetch_add(1, Ordering::SeqCst) + 1;
            match seen >= self.stop_at {
                true => ControlFlow::Break(()),
                false => ControlFlow::Continue(()),
            }
        })
    }
}

// ── Without a server ─────────────────────────────────────────────────

/// A sibling share of the same server and account may copy here; another
/// server, port, or account, or another backend, never asks.
#[test]
fn only_a_share_of_the_same_server_and_account_may_copy_here() {
    let here = make_test_volume_for(params("nas.local", "media", 445, None));
    let ask = |source: &dyn Volume| here.may_copy_on_server_from(source);

    assert!(ask(&here), "this very share");
    assert!(
        ask(&make_test_volume_for(params("NAS.local", "photos", 445, Some("guest")))),
        "a sibling share: hosts and accounts compare case-insensitively"
    );
    assert!(
        !ask(&make_test_volume_for(params("other.local", "photos", 445, None))),
        "another server"
    );
    assert!(
        !ask(&make_test_volume_for(params("nas.local", "photos", 10445, None))),
        "another port is another server"
    );
    assert!(
        !ask(&make_test_volume_for(params(
            "nas.local",
            "photos",
            445,
            Some("test_user_1")
        ))),
        "another account reads with other rights"
    );
    assert!(!ask(&InMemoryVolume::new("elsewhere")), "another backend");
}

/// Across shares, `ACCESS_DENIED` on the copychunk request itself is the
/// server refusing the cross-share copy, so the file streams; inside one share
/// it stays the permission refusal it is.
#[test]
fn a_refused_copychunk_across_shares_streams_and_within_one_stays_a_refusal() {
    use smb2::types::Command;
    use smb2::types::status::NtStatus;

    let vol = make_test_volume();
    let denied = || -> Result<(), smb2::Error> {
        Err(smb2::Error::Protocol {
            status: NtStatus::ACCESS_DENIED,
            command: Command::Ioctl,
        })
    };
    let ran_on = RanOn::Main(SessionGeneration::FIRST);
    assert!(matches!(
        vol.handle_copychunk_result(&vol, true, "copy_on_server(copychunk)", "a.bin", ran_on, denied()),
        Err(VolumeError::NotSupported)
    ));
    assert!(matches!(
        vol.handle_copychunk_result(&vol, false, "copy_on_server(copychunk)", "a.bin", ran_on, denied()),
        Err(VolumeError::PermissionDenied { .. })
    ));
    for status in [NtStatus::NOT_SUPPORTED, NtStatus::INVALID_DEVICE_REQUEST] {
        let refused: Result<(), smb2::Error> = Err(smb2::Error::Protocol {
            status,
            command: Command::Ioctl,
        });
        assert!(
            matches!(
                vol.handle_copychunk_result(&vol, true, "copy_on_server(resume key)", "a.bin", ran_on, refused),
                Err(VolumeError::NotSupported)
            ),
            "{status:?} must read as NotSupported"
        );
    }
}

/// A source-side refusal names the file the way the SOURCE share shows it,
/// ❌ never under the destination's mount.
#[test]
fn a_missing_source_on_a_sibling_share_is_named_under_its_own_mount() {
    use smb2::types::Command;
    use smb2::types::status::NtStatus;

    let here = make_test_volume_for(params("nas.local", "media", 445, None));
    let there = make_test_volume_for(params("nas.local", "photos", 445, None));
    let missing: Result<(), smb2::Error> = Err(smb2::Error::Protocol {
        status: NtStatus::OBJECT_NAME_NOT_FOUND,
        command: Command::Create,
    });
    let result = here.handle_copy_result_about(
        &there,
        "copy_on_server(open source)",
        "clip.mp4",
        SessionGeneration::FIRST,
        missing,
    );
    assert!(
        matches!(&result, Err(VolumeError::NotFound(path)) if path == "/Volumes/photos/clip.mp4"),
        "{result:?}"
    );
}

// ── Against the many-shares fixture ──────────────────────────────────

/// Two volumes of one server, each with an empty directory of its own.
async fn two_shares() -> (SmbVolume, SmbVolume, String) {
    let source = make_docker_share_volume("share_01").await;
    let dest = make_docker_share_volume("share_02").await;
    let dir = test_dir_name();
    for vol in [&source, &dest] {
        ensure_clean(vol, &dir).await;
        vol.create_directory(&app_at(vol.root(), &dir)).await.unwrap();
    }
    (source, dest, dir)
}

async fn clean_both(source: &SmbVolume, dest: &SmbVolume, dir: &str) {
    ensure_clean(source, dir).await;
    ensure_clean(dest, dir).await;
}

/// THE cell: Samba copies between two shares of one connection, byte for byte,
/// and the client's wire carries control frames only.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "Requires Docker SMB containers (./apps/desktop/test/smb-servers/start.sh)"]
async fn smb_integration_copy_across_shares_sends_no_file_bytes_through_the_client() {
    let (source, dest, dir) = two_shares().await;
    let bytes = payload(PAYLOAD);
    let (from, to) = (format!("{dir}/clip.bin"), format!("{dir}/clip-copy.bin"));
    source.create_file(&app_at(source.root(), &from), &bytes).await.unwrap();
    // Open the transfer session before counting: its login isn't the copy's.
    drop(dest.transfer_lease().await.expect("a connected volume leases"));
    let before = wire_bytes(&source) + wire_bytes(&dest);

    let written = dest
        .copy_on_server(
            &source,
            &app_at(source.root(), &from),
            &app_at(dest.root(), &to),
            WriteMode::CreateOrReplace,
            &StopAt::never(),
        )
        .await
        .expect("Samba copies across shares of one session");

    let spent = wire_bytes(&source) + wire_bytes(&dest) - before;
    assert_eq!(written.bytes, PAYLOAD as u64);
    assert!(
        spent < CONTROL_FRAMES_BUDGET,
        "a server-side copy moved too much over the client's wire (payload {PAYLOAD}, wire {spent})"
    );
    assert_eq!(
        hash_volume_file_at(&dest, &app_at(dest.root(), &to)).await,
        hash_bytes(&bytes),
        "the copy must hold exactly the source's bytes"
    );
    clean_both(&source, &dest, &dir).await;
}

/// The sibling share's tree is connected once and kept on the transfer
/// session, so a folder of files pays one TREE_CONNECT, not one per file.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "Requires Docker SMB containers (./apps/desktop/test/smb-servers/start.sh)"]
async fn smb_integration_copy_across_shares_keeps_one_tree_for_many_files() {
    let (source, dest, dir) = two_shares().await;
    for i in 0..3 {
        let from = format!("{dir}/f{i}.txt");
        source
            .create_file(&app_at(source.root(), &from), format!("file {i}").as_bytes())
            .await
            .unwrap();
        dest.copy_on_server(
            &source,
            &app_at(source.root(), &from),
            &app_at(dest.root(), &format!("{dir}/f{i}.txt")),
            WriteMode::CreateOrReplace,
            &StopAt::never(),
        )
        .await
        .unwrap();
    }
    let member = dest
        .inner
        .transfer
        .member_for_test()
        .expect("the copies rode the transfer session");
    assert_eq!(member.sibling_trees.len_for_test().await, 1);
    assert_eq!(
        dest.read_range(&app_at(dest.root(), &format!("{dir}/f2.txt")), 0, 64)
            .await
            .unwrap(),
        b"file 2"
    );
    clean_both(&source, &dest, &dir).await;
}

/// With the transfer session down, the copy rides the main session on a tree
/// connected for that one copy, and still stays on the server.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "Requires Docker SMB containers (./apps/desktop/test/smb-servers/start.sh)"]
async fn smb_integration_copy_across_shares_on_the_main_session_stays_on_the_server() {
    let (source, dest, dir) = two_shares().await;
    let bytes = payload(PAYLOAD);
    let (from, to) = (format!("{dir}/clip.bin"), format!("{dir}/clip-copy.bin"));
    source.create_file(&app_at(source.root(), &from), &bytes).await.unwrap();
    dest.inner.transfer.close();
    let before = wire_bytes(&source) + wire_bytes(&dest);

    dest.copy_on_server(
        &source,
        &app_at(source.root(), &from),
        &app_at(dest.root(), &to),
        WriteMode::CreateOrReplace,
        &StopAt::never(),
    )
    .await
    .expect("the main session copies across shares too");

    let spent = wire_bytes(&source) + wire_bytes(&dest) - before;
    assert!(
        spent < CONTROL_FRAMES_BUDGET,
        "too much over the client's wire: {spent}"
    );
    assert_eq!(
        hash_volume_file_at(&dest, &app_at(dest.root(), &to)).await,
        hash_bytes(&bytes)
    );
    clean_both(&source, &dest, &dir).await;
}

/// A Cancel between slices stops the copy, takes the partial with it, and
/// leaves the source alone.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "Requires Docker SMB containers (./apps/desktop/test/smb-servers/start.sh)"]
async fn smb_integration_copy_across_shares_cancel_leaves_nothing_behind() {
    let (source, dest, dir) = two_shares().await;
    let bytes = payload(PAYLOAD);
    let (from, to) = (format!("{dir}/clip.bin"), format!("{dir}/clip-copy.bin"));
    source.create_file(&app_at(source.root(), &from), &bytes).await.unwrap();

    let result = dest
        .copy_on_server(
            &source,
            &app_at(source.root(), &from),
            &app_at(dest.root(), &to),
            WriteMode::CreateOrReplace,
            &StopAt {
                checkpoints: AtomicUsize::new(0),
                stop_at: 2,
            },
        )
        .await;

    assert!(matches!(result, Err(VolumeError::Cancelled(_))), "{result:?}");
    assert!(
        !dest.exists(&app_at(dest.root(), &to)).await,
        "a canceled copy must not leave its partial"
    );
    assert_eq!(
        hash_volume_file_at(&source, &app_at(source.root(), &from)).await,
        hash_bytes(&bytes)
    );
    clean_both(&source, &dest, &dir).await;
}

/// The fallback: a sibling share this session can't connect to (here, one the
/// server doesn't have) answers `NotSupported` before the destination is
/// touched, the engine's "stream it" signal.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "Requires Docker SMB containers (./apps/desktop/test/smb-servers/start.sh)"]
async fn smb_integration_copy_across_shares_a_share_the_session_cannot_reach_streams() {
    let dest = make_docker_share_volume("share_02").await;
    let dir = test_dir_name();
    ensure_clean(&dest, &dir).await;
    dest.create_directory(&app_at(dest.root(), &dir)).await.unwrap();
    let unreachable = make_test_volume_for(params("127.0.0.1", "share_99", many_shares_port(), None));
    assert!(
        dest.may_copy_on_server_from(&unreachable),
        "same server and account: ask"
    );
    let to = app_at(dest.root(), &format!("{dir}/clip-copy.bin"));

    let result = dest
        .copy_on_server(
            &unreachable,
            &app_at(unreachable.root(), "clip.bin"),
            &to,
            WriteMode::CreateOrReplace,
            &StopAt::never(),
        )
        .await;

    assert!(matches!(result, Err(VolumeError::NotSupported)), "{result:?}");
    assert!(!dest.exists(&to).await, "a refusal leaves the destination untouched");
    ensure_clean(&dest, &dir).await;
}
