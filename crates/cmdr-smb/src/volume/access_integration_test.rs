//! A staged file gets another file's access list before its first byte (`access.rs`), against real
//! servers.
//!
//! The `smb_integration_*` cells run on the guest fixture, a Samba that makes a list up from the
//! Unix mode, with a [`FrameProxy`] in front where a server has to say no or go away. Start it with
//! `apps/desktop/test/smb-servers/start.sh`.
//!
//! The `smb_acl_*` cells need two accounts and a share that keeps whole lists: smb2's own `smb-acl`
//! fixture. In the smb2 repo, run
//! `docker compose -f crates/smb2/tests/docker/internal/docker-compose.yml up -d --build smb-acl`,
//! then `CMDR_SMB_ACL_FIXTURE=1 cargo nextest run -p cmdr-smb --run-ignored all -E 'test(smb_acl_)'`.
//! Without the variable each prints "skipped" and passes: the lane doesn't start that container.

use std::collections::HashSet;
use std::ops::ControlFlow;
use std::pin::Pin;
use std::sync::Mutex;
use std::sync::atomic::AtomicUsize;

use cmdr_fs::ignore_poison::IgnorePoison;
use cmdr_fs::volume::{GivenAccess, NotPublished, StreamLength, WriteMode};
use smb2::SecurityDescriptor;

use super::access_list::access_list_test::{ALLOW, Entry, FULL, READ, file};
use super::access_list::{EVERYONE, Verdict, owner_of, weigh};
use super::frame_proxy::{Direction, FrameProxy, HEADER_LEN};
use super::test_support::*;
use super::*;

const KEPT: GivenAccess = GivenAccess {
    unsure: false,
    changed_hands: false,
};

const ACL_PORT: u16 = 10475;

/// A folder's right to delete what's in it, whatever that says itself (`FILE_DELETE_CHILD`).
const DELETE_CHILD: u32 = 0x40;
/// For what's made in the folder, and not the folder (`OBJECT_INHERIT_ACE | INHERIT_ONLY_ACE`).
const FOR_NEW_FILES: u8 = 0x09;

async fn volume_on(share: &str, port: u16, account: Option<&str>) -> SmbVolume {
    let password = account.map(|_| "testpass");
    connect_smb_volume(
        share,
        MountAnchor::at_share_root(TEST_MOUNT_ROOT),
        &cmdr_fs::volume::smb_volume_id("127.0.0.1", port, share),
        SmbConnectionParams::new("127.0.0.1", share, port, account, password),
        VolumeHost::detached(),
    )
    .await
    .unwrap_or_else(|e| panic!("no answer from 127.0.0.1:{port}; is the fixture up (this file's header)? ({e:?})"))
}

/// A folder of its own with `original` in it, on a volume nothing stands in front of.
struct Scratch {
    vol: SmbVolume,
    dir: String,
}

impl Scratch {
    async fn on(vol: SmbVolume) -> Self {
        let dir = test_dir_name();
        ensure_clean(&vol, &dir).await;
        vol.create_directory(&app_at(vol.root(), &dir)).await.expect("made");
        let scratch = Self { vol, dir };
        scratch.make("original").await;
        scratch
    }

    async fn make(&self, name: &str) {
        self.vol.create_file(&self.at(name), b"original").await.expect("made");
    }

    fn at(&self, name: &str) -> cmdr_fs::app_path::AppPathBuf {
        app_at(self.vol.root(), &format!("{}/{name}", self.dir))
    }

    async fn access(&self, name: &str) -> SecurityDescriptor {
        access_on(&self.vol, format!("{}/{name}", self.dir).trim_end_matches('/'))
            .await
            .expect("reads")
    }

    /// Lets nobody but its owner at `name`, on top of `others`.
    async fn only_its_owner(&self, name: &str, others: &[Entry<'_>]) -> SecurityDescriptor {
        let now = self.access(name).await;
        let owner = owner_of(&now).expect("somebody's").to_vec();
        let mut entries: Vec<Entry<'_>> = vec![(ALLOW, 0, FULL, &owner)];
        entries.extend_from_slice(others);
        if !entries.iter().any(|entry| entry.3 == EVERYONE) {
            entries.push((ALLOW, 0, 0, EVERYONE));
        }
        self.set(name, &file(&owner, 0, Some(&entries))).await;
        self.access(name).await
    }

    async fn set(&self, name: &str, wanted: &SecurityDescriptor) {
        let TransferLease { tree, mut conn, .. } = self.vol.transfer_lease().await.expect("connected");
        let path = format!("{}/{name}", self.dir);
        let dacl = wanted.dacl().expect("a list");
        tree.set_dacl(&mut conn, path.trim_end_matches('/'), dacl)
            .await
            .expect("set");
    }

    async fn names(&self) -> Vec<String> {
        let entries = self.vol.list_directory(&app_at(self.vol.root(), &self.dir), None).await;
        let mut names: Vec<_> = entries
            .expect("lists")
            .into_iter()
            .map(|entry| entry.name.wire().into_owned())
            .collect();
        names.sort();
        names
    }

    async fn end(self) {
        ensure_clean(&self.vol, &self.dir).await;
    }
}

async fn access_on(vol: &SmbVolume, path: &str) -> Result<SecurityDescriptor, smb2::Error> {
    let TransferLease { tree, mut conn, .. } = vol.transfer_lease().await.expect("connected");
    tree.get_security_descriptor(&mut conn, path).await
}

/// Writes `bytes` to `name` on `vol` with the access of `original`.
async fn write_on(
    vol: &SmbVolume,
    scratch: &Scratch,
    name: &str,
    stream: Box<dyn VolumeReadStream>,
    on_progress: &(dyn Fn(cmdr_fs::volume::StreamWriteProgress) -> ControlFlow<()> + Sync),
) -> Result<GivenAccess, NotPublished> {
    let length = stream.total_size();
    vol.write_giving_access(
        &scratch.at(name),
        WriteMode::CreateOrReplace,
        &scratch.at("original"),
        length,
        stream,
        on_progress,
    )
    .await
}

fn go_on(_: cmdr_fs::volume::StreamWriteProgress) -> ControlFlow<()> {
    ControlFlow::Continue(())
}

/// `bytes`, with `look` run before the first of them is handed over.
struct LooksFirst {
    bytes: Option<Vec<u8>>,
    length: u64,
    look: Option<Pin<Box<dyn Future<Output = ()> + Send>>>,
}

impl VolumeReadStream for LooksFirst {
    fn next_chunk(&mut self) -> Pin<Box<dyn Future<Output = Option<Result<Vec<u8>, VolumeError>>> + Send + '_>> {
        Box::pin(async {
            let bytes = self.bytes.take()?;
            if let Some(look) = self.look.take() {
                look.await;
            }
            Some(Ok(bytes))
        })
    }
    fn total_size(&self) -> StreamLength {
        StreamLength::Known(self.length)
    }
    fn bytes_read(&self) -> u64 {
        0
    }
    fn modified_at(&self) -> Option<std::time::SystemTime> {
        None
    }
}

/// ❗ Whatever its size: the one-frame write would put a small file's bytes there with the CREATE.
#[tokio::test]
#[ignore = "Requires Docker SMB containers (./apps/desktop/test/smb-servers/start.sh)"]
async fn smb_integration_a_private_file_is_private_before_its_first_byte() {
    let scratch = Scratch::on(make_docker_volume().await).await;
    scratch.make("plain").await;
    let private = scratch.only_its_owner("original", &[]).await;
    assert_eq!(weigh(&private, &scratch.access("plain").await), Verdict::OpensUp);
    let writes = make_docker_volume().await;

    for size in [12, 600_000] {
        let bytes = vec![7u8; size];
        // The stream's type borrows nothing, so what looks has all of its own.
        let (looks, seen) = (make_docker_volume().await, Arc::new(AtomicBool::new(false)));
        let (path, wanted, sees) = (format!("{}/new", scratch.dir), private.clone(), Arc::clone(&seen));
        let entry = scratch.at("new");
        let look = async move {
            let now = access_on(&looks, &path).await.expect("reads");
            assert_eq!(weigh(&wanted, &now), Verdict::Same, "{now:?}");
            let there = looks.fresh_metadata(&entry).await.expect("there");
            assert_eq!(there.size, Some(0), "nothing went out yet");
            sees.store(true, Ordering::SeqCst);
        };
        let stream = LooksFirst {
            bytes: Some(bytes.clone()),
            length: size as u64,
            look: Some(Box::pin(look)),
        };

        let given = write_on(&writes, &scratch, "new", Box::new(stream), &go_on).await;

        assert_eq!(given.expect("written"), KEPT);
        assert!(seen.load(Ordering::SeqCst));
        let read = drain(scratch.vol.open_read_stream(&scratch.at("new")).await.expect("opens")).await;
        assert_eq!(read, bytes);
        assert_eq!(weigh(&private, &scratch.access("new").await), Verdict::Same);
        scratch.vol.delete(&scratch.at("new")).await.expect("deleted");
    }
    scratch.end().await;
}

/// What a lean zip edit does: an empty file with the zip's access, then the server's own copy.
#[tokio::test]
#[ignore = "Requires Docker SMB containers (./apps/desktop/test/smb-servers/start.sh)"]
async fn smb_integration_a_server_side_copy_keeps_the_access_an_empty_file_got() {
    let scratch = Scratch::on(make_docker_volume().await).await;
    let private = scratch.only_its_owner("original", &[]).await;
    let given = write_on(&scratch.vol, &scratch, "new", inline_read_stream(Vec::new()), &go_on).await;
    assert_eq!(given.expect("written"), KEPT);

    let copied = scratch
        .vol
        .copy_within(&scratch.at("original"), &scratch.at("new"), &|_, _| {
            ControlFlow::Continue(())
        })
        .await;

    assert_eq!(copied.expect("copied"), 8);
    assert_eq!(weigh(&private, &scratch.access("new").await), Verdict::Same);
    scratch.end().await;
}

/// On top of a streamed upload's own frames: both lists read at once (one round trip), and only for
/// a file whose access a new one wouldn't have, three more (two to set it, one to read it back, with
/// the question whether it can still be deleted beside that).
#[tokio::test]
#[ignore = "Requires Docker SMB containers (./apps/desktop/test/smb-servers/start.sh)"]
async fn smb_integration_giving_access_costs_two_reads_and_only_a_different_file_more() {
    let scratch = Scratch::on(make_counting_volume().await).await;
    let cost = async || {
        let before = request_counts(&scratch.vol).await;
        let bytes = inline_read_stream(b"mine".to_vec());
        let given = write_on(&scratch.vol, &scratch, "new", bytes, &go_on).await;
        assert_eq!(given.expect("written"), KEPT);
        let after = request_counts(&scratch.vol).await;
        scratch.vol.delete(&scratch.at("new")).await.expect("deleted");
        (after.0 - before.0, after.1 - before.1)
    };
    // The upload's own: the open (CREATE and three questions about the file), WRITE, FLUSH, CLOSE,
    // and the stat for the listing (five in one frame). Each list read: CREATE+QUERY_INFO+CLOSE.
    assert_eq!(cost().await, (12 + 6, 2 + 2), "alike");
    scratch.only_its_owner("original", &[]).await;
    // CREATE+SET_INFO, a CLOSE, one more read, and a CREATE+CLOSE sent beside it.
    assert_eq!(cost().await, (12 + 14, 2 + 5), "different");
    scratch.end().await;
}

/// ❗ Somebody locks the old file down while the new one uploads. The new one lies there with the list
/// from before, and would bring it back.
#[tokio::test]
#[ignore = "Requires Docker SMB containers (./apps/desktop/test/smb-servers/start.sh)"]
async fn smb_integration_access_tightened_during_the_upload_goes_on_before_the_swap() {
    let scratch = Scratch::on(make_counting_volume().await).await;
    let bytes = inline_read_stream(b"mine".to_vec());
    let given = write_on(&scratch.vol, &scratch, "new", bytes, &go_on).await;
    assert_eq!(given.expect("written"), KEPT);
    let (new, original) = (scratch.at("new"), scratch.at("original"));
    let renew = async || {
        let before = request_counts(&scratch.vol).await;
        let given = scratch.vol.renew_access(&new, &original).await;
        assert_eq!(given.expect("still the same people"), KEPT);
        let after = request_counts(&scratch.vol).await;
        (after.0 - before.0, after.1 - before.1)
    };
    // Both lists at once, so one round trip.
    assert_eq!(renew().await, (6, 2), "nobody changed a thing");

    let private = scratch.only_its_owner("original", &[]).await;
    assert_eq!(weigh(&private, &scratch.access("new").await), Verdict::OpensUp);
    renew().await;
    assert_eq!(weigh(&private, &scratch.access("new").await), Verdict::Same);
    assert_eq!(renew().await, (6, 2), "and that's that");

    // A server that takes no list: nothing may land.
    scratch.make("open").await;
    let proxy = no_list_taken(ACCESS_DENIED).await;
    let vol = volume_on("public", proxy.0.port(), None).await;
    let refused = vol.renew_access(&scratch.at("open"), &original).await;
    assert!(matches!(refused, Err(NotPublished::AccessWouldChange)), "{refused:?}");
    scratch.end().await;
}

/// Canceled with the list on and nothing uploaded.
#[tokio::test]
#[ignore = "Requires Docker SMB containers (./apps/desktop/test/smb-servers/start.sh)"]
async fn smb_integration_a_cancel_right_after_the_access_went_on_leaves_nothing() {
    let scratch = Scratch::on(make_docker_volume().await).await;
    scratch.only_its_owner("original", &[]).await;
    let heard = Mutex::new(Vec::new());
    let stop = |progress: cmdr_fs::volume::StreamWriteProgress| {
        heard.lock_ignore_poison().push(progress.bytes_written);
        ControlFlow::Break(())
    };

    let bytes = inline_read_stream(vec![1; 600_000]);
    let outcome = write_on(&scratch.vol, &scratch, "new", bytes, &stop).await;

    assert!(
        matches!(outcome, Err(NotPublished::Volume(VolumeError::Cancelled(_)))),
        "{outcome:?}"
    );
    assert_eq!(*heard.lock_ignore_poison(), [0]);
    assert_eq!(scratch.names().await, ["original"]);
    scratch.end().await;
}

// ── A server that says no, or goes away ──────────────────────────────────────

const STATUS_AT: usize = 8;
const COMMAND_AT: usize = 12;
const MESSAGE_ID_AT: usize = 24;
const INFO_TYPE_AT: usize = HEADER_LEN + 2;
/// `AdditionalInformation` in a SET_INFO request (MS-SMB2 § 2.2.39): which parts to set.
const PARTS_AT: usize = HEADER_LEN + 12;
const WRITE: u8 = 9;
const QUERY_INFO: u8 = 16;
const SET_INFO: u8 = 17;
const SECURITY: u8 = 3;

const ACCESS_DENIED: u32 = 0xC000_0022;
const USER_SESSION_DELETED: u32 = 0xC000_0203;

/// A question or change about permissions, counted over all of them on a connection.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Step {
    Read(usize),
    Set,
}

/// A proxy that answers `step` with `status`, and counts the WRITEs that went through.
async fn answering(step: Step, status: u32) -> (FrameProxy, Arc<AtomicUsize>) {
    let writes = Arc::new(AtomicUsize::new(0));
    let counted = Arc::clone(&writes);
    let proxy = FrameProxy::start(guest_port(), move || {
        let (hit, reads, writes) = (Mutex::new(HashSet::new()), AtomicUsize::new(0), Arc::clone(&counted));
        move |direction, message: &mut [u8]| {
            let id = message[MESSAGE_ID_AT..MESSAGE_ID_AT + 8].to_vec();
            if direction == Direction::Responses {
                if hit.lock_ignore_poison().remove(&id) {
                    message[STATUS_AT..STATUS_AT + 4].copy_from_slice(&status.to_le_bytes());
                }
                return;
            }
            let about_permissions = message.get(INFO_TYPE_AT) == Some(&SECURITY);
            let is_it = match message[COMMAND_AT] {
                WRITE => {
                    writes.fetch_add(1, Ordering::SeqCst);
                    false
                }
                QUERY_INFO if about_permissions => Step::Read(reads.fetch_add(1, Ordering::SeqCst)) == step,
                SET_INFO if about_permissions => step == Step::Set,
                _ => false,
            };
            if is_it {
                hit.lock_ignore_poison().insert(id);
            }
        }
    })
    .await;
    (proxy, writes)
}

/// ❗ Refused before a byte of it is on the share, and nothing stays there.
#[tokio::test]
#[ignore = "Requires Docker SMB containers (./apps/desktop/test/smb-servers/start.sh)"]
async fn smb_integration_a_refused_list_that_would_open_the_file_up_uploads_nothing() {
    let scratch = Scratch::on(make_docker_volume().await).await;
    let private = scratch.only_its_owner("original", &[]).await;
    let proxy = no_list_taken(ACCESS_DENIED).await;
    let vol = volume_on("public", proxy.0.port(), None).await;

    let outcome = write_on(&vol, &scratch, "new", inline_read_stream(vec![1; 600_000]), &go_on).await;

    assert!(matches!(outcome, Err(NotPublished::AccessWouldChange)), "{outcome:?}");
    assert_eq!(proxy.1.load(Ordering::SeqCst), 0, "no WRITE went out");
    assert_eq!(scratch.names().await, ["original"]);
    assert!(scratch.access("original").await.grants_same_access_as(&private));
    scratch.end().await;
}

/// "Done" from a server that did nothing: only the read back tells.
#[tokio::test]
#[ignore = "Requires Docker SMB containers (./apps/desktop/test/smb-servers/start.sh)"]
async fn smb_integration_a_list_the_server_only_says_it_took_uploads_nothing() {
    let scratch = Scratch::on(make_docker_volume().await).await;
    scratch.only_its_owner("original", &[]).await;
    let proxy = no_list_taken(0).await;
    let vol = volume_on("public", proxy.0.port(), None).await;

    let outcome = write_on(&vol, &scratch, "new", inline_read_stream(vec![1; 600_000]), &go_on).await;

    assert!(matches!(outcome, Err(NotPublished::AccessWouldChange)), "{outcome:?}");
    assert_eq!(proxy.1.load(Ordering::SeqCst), 0, "no WRITE went out");
    assert_eq!(scratch.names().await, ["original"]);
    scratch.end().await;
}

/// A proxy whose server sets nothing when asked to set a list, and answers `status`.
async fn no_list_taken(status: u32) -> (FrameProxy, Arc<AtomicUsize>) {
    let writes = Arc::new(AtomicUsize::new(0));
    let counted = Arc::clone(&writes);
    let proxy = FrameProxy::start(guest_port(), move || {
        let (sets, writes) = (Mutex::new(HashSet::new()), Arc::clone(&counted));
        move |direction, message: &mut [u8]| {
            let id = message[MESSAGE_ID_AT..MESSAGE_ID_AT + 8].to_vec();
            match (direction, message[COMMAND_AT]) {
                (Direction::Requests, WRITE) => {
                    writes.fetch_add(1, Ordering::SeqCst);
                }
                (Direction::Requests, SET_INFO) if message[INFO_TYPE_AT] == SECURITY => {
                    message[PARTS_AT..PARTS_AT + 4].copy_from_slice(&0u32.to_le_bytes());
                    sets.lock_ignore_poison().insert(id);
                }
                (Direction::Responses, SET_INFO) if sets.lock_ignore_poison().remove(&id) => {
                    message[STATUS_AT..STATUS_AT + 4].copy_from_slice(&status.to_le_bytes());
                }
                _ => {}
            }
        }
    })
    .await;
    (proxy, writes)
}

/// The list of the original, or of the new file, that this account may not see: the save lands,
/// and says that nobody can tell.
#[tokio::test]
#[ignore = "Requires Docker SMB containers (./apps/desktop/test/smb-servers/start.sh)"]
async fn smb_integration_a_list_nobody_may_read_leaves_the_file_unsure() {
    let scratch = Scratch::on(make_docker_volume().await).await;
    let (proxy, _) = answering(Step::Read(0), ACCESS_DENIED).await;
    let vol = volume_on("public", proxy.port(), None).await;

    let given = write_on(&vol, &scratch, "new", inline_read_stream(b"mine".to_vec()), &go_on).await;

    assert!(given.expect("written").unsure);
    assert_eq!(scratch.names().await, ["new", "original"]);
    scratch.end().await;
}

/// ❗ At every step: a server that's gone is gone, ❌ never one without permissions.
#[tokio::test]
#[ignore = "Requires Docker SMB containers (./apps/desktop/test/smb-servers/start.sh)"]
async fn smb_integration_a_session_lost_over_the_access_is_a_lost_session() {
    let scratch = Scratch::on(make_docker_volume().await).await;
    scratch.only_its_owner("original", &[]).await;
    for step in [Step::Read(0), Step::Read(1), Step::Set, Step::Read(2)] {
        let (proxy, writes) = answering(step, USER_SESSION_DELETED).await;
        let vol = volume_on("public", proxy.port(), None).await;

        let outcome = write_on(&vol, &scratch, "new", inline_read_stream(vec![1; 600_000]), &go_on).await;

        assert!(
            matches!(&outcome, Err(NotPublished::Volume(error)) if error.is_a_fault_that_may_pass()),
            "{step:?}: {outcome:?}"
        );
        assert_eq!(writes.load(Ordering::SeqCst), 0, "{step:?}");
        let _ = scratch.vol.delete(&scratch.at("new")).await;
    }
    scratch.end().await;
}

// ── Two accounts, and a share that keeps whole lists (`smb-acl`) ─────────────

#[allow(
    clippy::print_stderr,
    reason = "a skip notice belongs in the test runner's captured output, where nextest attributes it to the cell"
)]
fn acl_fixture_not_requested() -> bool {
    let skipped = std::env::var("CMDR_SMB_ACL_FIXTURE").as_deref() != Ok("1");
    if skipped {
        eprintln!("skipped: needs smb2's smb-acl container and CMDR_SMB_ACL_FIXTURE=1");
    }
    skipped
}

/// testuser's, in a folder that otheruser may change too.
async fn testusers(share: &str) -> Scratch {
    let scratch = Scratch::on(volume_on(share, ACL_PORT, Some("testuser")).await).await;
    if share != "noacls" {
        let owner = owner_of(&scratch.access("").await).expect("somebody's").to_vec();
        let open = file(&owner, 0, Some(&[(ALLOW, 0, FULL, &owner), (ALLOW, 0, FULL, EVERYONE)]));
        scratch.set("", &open).await;
    }
    scratch
}

async fn sid_of_otheruser(scratch: &Scratch) -> Vec<u8> {
    let other = volume_on(&scratch.vol.inner.share_name, ACL_PORT, Some("otheruser")).await;
    let probe = scratch.at("probe");
    other.create_file(&probe, b"").await.expect("made");
    let sid = owner_of(&scratch.access("probe").await).expect("somebody's").to_vec();
    other.delete(&probe).await.expect("deleted");
    sid
}

/// Saves of somebody else's file change its owner every time. ❗ Not a note each time: the same
/// people may open it.
#[tokio::test]
#[ignore = "Requires smb2's smb-acl container and CMDR_SMB_ACL_FIXTURE=1 (see this file's header)"]
async fn smb_acl_a_save_of_somebody_elses_file_opens_it_to_the_same_people() {
    if acl_fixture_not_requested() {
        return;
    }
    for share in ["modes", "acls"] {
        let scratch = testusers(share).await;
        let them = sid_of_otheruser(&scratch).await;
        let other = volume_on(share, ACL_PORT, Some("otheruser")).await;
        for (what, others) in [
            ("everybody reads", vec![(ALLOW, 0, READ, EVERYONE)]),
            ("they read", vec![(ALLOW, 0, READ, them.as_slice())]),
        ] {
            let was = scratch.only_its_owner("original", &others).await;

            let given = write_on(&other, &scratch, "new", inline_read_stream(b"theirs".to_vec()), &go_on).await;

            let now = scratch.access("new").await;
            assert_eq!(
                given.expect("written"),
                GivenAccess {
                    unsure: false,
                    changed_hands: true,
                },
                "{share}, {what}: {was:?} became {now:?}"
            );
            // And back: the first owner saves it again.
            let (new, back) = (scratch.at("new"), scratch.at("back"));
            let back = scratch.vol.write_giving_access(
                &back,
                WriteMode::CreateOrReplace,
                &new,
                StreamLength::Known(4),
                inline_read_stream(b"mine".to_vec()),
                &go_on,
            );
            let back = back.await.expect("written");
            assert!(back.changed_hands && !back.unsure, "{share}, {what}: {back:?}");
            for name in ["new", "back"] {
                scratch.vol.delete(&scratch.at(name)).await.expect("deleted");
            }
        }
        scratch.end().await;
    }
}

/// The other account can't read what the first keeps to itself.
#[tokio::test]
#[ignore = "Requires smb2's smb-acl container and CMDR_SMB_ACL_FIXTURE=1 (see this file's header)"]
async fn smb_acl_a_private_file_keeps_the_others_out() {
    if acl_fixture_not_requested() {
        return;
    }
    for share in ["modes", "acls"] {
        let scratch = testusers(share).await;
        scratch.only_its_owner("original", &[]).await;
        let other = volume_on(share, ACL_PORT, Some("otheruser")).await;

        let bytes = inline_read_stream(b"private".to_vec());
        let given = write_on(&scratch.vol, &scratch, "new", bytes, &go_on).await;

        assert_eq!(given.expect("written"), KEPT, "{share}");
        for name in ["original", "new"] {
            let opened = other.open_read_stream(&scratch.at(name)).await;
            assert!(
                matches!(opened, Err(VolumeError::PermissionDenied { .. })),
                "{share}: {name} opened"
            );
        }
        scratch.end().await;
    }
}

/// A list that lets this account only read it doesn't stop the upload that brings the new bytes.
#[tokio::test]
#[ignore = "Requires smb2's smb-acl container and CMDR_SMB_ACL_FIXTURE=1 (see this file's header)"]
async fn smb_acl_a_list_that_forbids_writing_doesnt_stop_the_upload() {
    if acl_fixture_not_requested() {
        return;
    }
    let scratch = testusers("acls").await;
    let owner = owner_of(&scratch.access("original").await)
        .expect("somebody's")
        .to_vec();
    scratch
        .set("original", &file(&owner, 0, Some(&[(ALLOW, 0, READ, &owner)])))
        .await;

    let bytes = vec![9u8; 600_000];
    let given = write_on(&scratch.vol, &scratch, "new", inline_read_stream(bytes.clone()), &go_on).await;

    assert_eq!(given.expect("written"), KEPT);
    let read = drain(scratch.vol.open_read_stream(&scratch.at("new")).await.expect("opens")).await;
    assert_eq!(read, bytes);
    scratch.end().await;
}

/// ❗ The old list lets this account only read, and the folder lets nobody delete what's in it: with
/// that list on, the staged file could never land, and never be taken away again either.
#[tokio::test]
#[ignore = "Requires smb2's smb-acl container and CMDR_SMB_ACL_FIXTURE=1 (see this file's header)"]
async fn smb_acl_a_list_nobody_could_delete_the_file_under_uploads_nothing_and_leaves_nothing() {
    if acl_fixture_not_requested() {
        return;
    }
    let scratch = testusers("acls").await;
    let owner = owner_of(&scratch.access("original").await)
        .expect("somebody's")
        .to_vec();
    let read_only = file(&owner, 0, Some(&[(ALLOW, 0, READ, &owner)]));
    let folder = [
        (ALLOW, 0, FULL & !DELETE_CHILD, EVERYONE),
        (ALLOW, FOR_NEW_FILES, FULL, EVERYONE),
    ];
    scratch.set("original", &read_only).await;
    scratch.set("", &file(&owner, 0, Some(&folder))).await;
    let asked = Arc::new(AtomicBool::new(false));
    let asks = Arc::clone(&asked);
    let stream = LooksFirst {
        bytes: Some(vec![9; 600_000]),
        length: 600_000,
        look: Some(Box::pin(async move { asks.store(true, Ordering::SeqCst) })),
    };

    let outcome = write_on(&scratch.vol, &scratch, "new", Box::new(stream), &go_on).await;

    let left = scratch.names().await;
    for name in &left {
        let all = file(&owner, 0, Some(&[(ALLOW, 0, FULL, &owner)]));
        scratch.set(name, &all).await;
    }
    scratch.end().await;
    assert!(matches!(outcome, Err(NotPublished::AccessWouldChange)), "{outcome:?}");
    assert!(!asked.load(Ordering::SeqCst), "not a byte was asked for");
    assert_eq!(left, ["original"]);
}

/// No list anywhere: nothing to keep, and nothing to say.
#[tokio::test]
#[ignore = "Requires smb2's smb-acl container and CMDR_SMB_ACL_FIXTURE=1 (see this file's header)"]
async fn smb_acl_a_share_that_keeps_none_says_nothing() {
    if acl_fixture_not_requested() {
        return;
    }
    let scratch = testusers("noacls").await;
    let given = write_on(
        &scratch.vol,
        &scratch,
        "new",
        inline_read_stream(b"mine".to_vec()),
        &go_on,
    )
    .await;
    assert_eq!(given.expect("written"), KEPT);
    scratch.end().await;
}
