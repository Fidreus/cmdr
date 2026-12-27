//! Who may open a file on a share once it was edited and saved back: the same people as before.
//!
//! What the backend does on the wire, step by step, is `cmdr-smb`'s `access_integration_test.rs`.
//! The `smb_acl_*` cells need its two accounts, and skip themselves without
//! `CMDR_SMB_ACL_FIXTURE=1` (that file's header says how to start the container).

use cmdr_operations::{SaveOutcome, SaveRefusal};
use cmdr_smb::volume::{MountAnchor, SmbConnectionParams, SmbVolume, connect_smb_volume};
use smb2::{SecurityDescriptor, SmbClient, Tree};

use super::network_save_back_server_test_support::{
    a_save_into_a_zip_lands_and_undoes, a_zip_beside_it, session_over, undoes,
};
use super::network_save_back_test_support::{EDIT_BYTES, FILE, ORIGINAL, SaveSession, landed};
use super::network_transfer_test_support::{place_on, self_describing_bytes};
use super::smb_save_back_test::session_on;
use super::smb_test_support::*;
use super::suite_host;

const ACL_PORT: u16 = 10475;

const FULL: u32 = 0x001F_01FF;
const READ: u32 = 0x0012_0089;
const READ_CONTROL: u32 = 0x0002_0000;
const WRITE_DAC: u32 = 0x0004_0000;
/// Handed down to what's made in the folder (`OBJECT_INHERIT_ACE | CONTAINER_INHERIT_ACE`).
const HANDED_DOWN: u8 = 0x03;

/// `S-1-1-0` and `S-1-3-4`.
const EVERYONE: &[u8] = &[1, 1, 0, 0, 0, 0, 0, 1, 0, 0, 0, 0];
const OWNER_RIGHTS: &[u8] = &[1, 1, 0, 0, 0, 0, 0, 3, 4, 0, 0, 0];

async fn volume_on(share: &str, port: u16, account: &str) -> SmbVolume {
    connect_smb_volume(
        share,
        MountAnchor::at_share_root(TEST_MOUNT_ROOT),
        &cmdr_fs::volume::smb_volume_id("127.0.0.1", port, share),
        SmbConnectionParams::new("127.0.0.1", share, port, Some(account), Some("testpass")),
        suite_host::volume_host(),
    )
    .await
    .unwrap_or_else(|e| panic!("no answer from 127.0.0.1:{port}; is the fixture up? ({e:?})"))
}

/// An account's own look at a share, past Cmdr.
struct Account {
    client: SmbClient,
    tree: Tree,
}

impl Account {
    async fn on(share: &str, port: u16, account: &str) -> Self {
        Self::at(&format!("127.0.0.1:{port}"), share, account, "testpass").await
    }

    async fn at(address: &str, share: &str, account: &str, password: &str) -> Self {
        let mut client = smb2::connect(address, account, password).await.expect("connects");
        let tree = client.connect_share(share).await.expect("the share");
        Self { client, tree }
    }

    async fn access(&mut self, path: &str) -> SecurityDescriptor {
        let asked = self.client.get_security_descriptor(&mut self.tree, path);
        asked.await.expect("reads")
    }

    async fn may_read(&mut self, path: &str) -> bool {
        match self.client.read_file(&mut self.tree, path).await {
            Ok(_) => true,
            Err(e) if e.kind() == smb2::ErrorKind::AccessDenied => false,
            Err(e) => panic!("{path}: {e}"),
        }
    }

    /// Lets in exactly who `entries` name, and answers the list as the server keeps it.
    async fn allow(&mut self, path: &str, entries: &[(u8, u32, &[u8])]) -> SecurityDescriptor {
        let wanted = allowing(entries);
        let dacl = wanted.dacl().expect("a list");
        self.client.set_dacl(&self.tree, path, dacl).await.expect("set");
        self.access(path).await
    }
}

/// A descriptor with a list of allow entries (flags, rights, who) and nothing else.
fn allowing(entries: &[(u8, u32, &[u8])]) -> SecurityDescriptor {
    let list: Vec<u8> = entries
        .iter()
        .flat_map(|(flags, rights, who)| {
            let mut entry = vec![0, *flags, 8 + who.len() as u8, 0];
            entry.extend(rights.to_le_bytes());
            entry.extend(*who);
            entry
        })
        .collect();
    let mut bytes = vec![1, 0, 4, 0x80];
    bytes.extend([0; 12]);
    bytes.extend(20u32.to_le_bytes());
    bytes.extend([2, 0]);
    bytes.extend((8 + list.len() as u16).to_le_bytes());
    bytes.extend((entries.len() as u32).to_le_bytes());
    bytes.extend(list);
    SecurityDescriptor::from_bytes(bytes).expect("a whole descriptor")
}

fn owner_of(descriptor: &SecurityDescriptor) -> Vec<u8> {
    let bytes = descriptor.as_bytes();
    let at = u32::from_le_bytes(bytes[4..8].try_into().expect("four")) as usize;
    let len = 8 + 4 * usize::from(bytes[at + 1]);
    bytes[at..at + len].to_vec()
}

/// `name` in the session's folder, as the share has it.
fn on_the_share(session: &SaveSession, name: &str) -> String {
    let at = session.at(name).wire().into_owned();
    let under = at.strip_prefix(TEST_MOUNT_ROOT).expect("under the mount root");
    under.trim_start_matches('/').to_owned()
}

/// Every way an edited private file goes back, on a Samba that makes its lists up from the Unix
/// mode: the usual NAS.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "Requires Docker SMB containers (./apps/desktop/test/smb-servers/start.sh)"]
async fn smb_integration_a_private_file_stays_private_through_saves_a_zip_and_undo() {
    let port = smb2::testing::auth_port();
    let volume = volume_on("private", port, "testuser").await;
    let mut me = Account::on("private", port, "testuser").await;
    let session = a_kept_session(volume, "smb-private").await;
    stays_private(&session, &mut me).await;
    session.end().await;
}

/// `site.conf` in a folder of its own on `volume`, open in an editor, with its original kept.
async fn a_kept_session(volume: SmbVolume, what: &str) -> SaveSession {
    let base = test_dir_name();
    ensure_clean(&volume, &base).await;
    let volume: Arc<dyn Volume> = Arc::new(volume);
    let dir = PathBuf::from(base);
    let made = volume.create_directory(&place_on(&*volume, &dir)).await;
    made.expect("the scratch dir");
    session_over(volume, dir, what).await
}

/// Saves, a copy beside, a zip, and undo, each of a file that only `me` may open. `me` owns it.
async fn stays_private(session: &SaveSession, me: &mut Account) {
    let path = on_the_share(session, FILE);
    let open = me.access(&path).await;
    let owner = owner_of(&open);
    let only_me: [(u8, u32, &[u8]); 2] = [(0, FULL, &owner), (0, 0, EVERYONE)];
    let private = me.allow(&path, &only_me).await;
    assert!(
        !private.grants_same_access_as(&open),
        "a new file is open to others here"
    );

    for bytes in [b"short".to_vec(), self_describing_bytes(EDIT_BYTES, "long")] {
        let saved = landed(session.save(FILE, &bytes, session.look(FILE).await).await);
        assert_eq!(session.read(FILE).await, bytes);
        assert!(!saved.unsure.any() && !saved.owner_changed, "{saved:?}");
        let now = me.access(&path).await;
        assert!(now.grants_same_access_as(&private), "{now:?}");
        assert_eq!(session.names().await, [FILE], "nothing beside it");
    }

    let beside = landed(session.save_beside(FILE, b"mine").await);
    assert!(!beside.unsure.any());
    let copy = "site (my edit).conf";
    assert_eq!(session.read(copy).await, b"mine");
    let now = me.access(&on_the_share(session, copy)).await;
    assert!(
        now.grants_same_access_as(&private),
        "as private as the original: {now:?}"
    );
    session.server.delete(&session.at(copy)).await.expect("deleted");

    undoes(session).await;
    assert_eq!(session.read(FILE).await, ORIGINAL);
    assert!(me.access(&path).await.grants_same_access_as(&private), "undone");
}

/// A zip is rewritten whole, and stays as private as it was.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "Requires Docker SMB containers (./apps/desktop/test/smb-servers/start.sh)"]
async fn smb_integration_a_private_zip_stays_private_when_a_file_in_it_is_saved() {
    let port = smb2::testing::auth_port();
    let volume = volume_on("private", port, "testuser").await;
    let mut me = Account::on("private", port, "testuser").await;
    let session = a_kept_session(volume, "smb-private-zip").await;
    a_zip_stays_private(&session, &mut me).await;
    session.end().await;
}

async fn a_zip_stays_private(session: &SaveSession, me: &mut Account) {
    let archive = a_zip_beside_it(session).await;
    let zip = on_the_share(session, "site.zip");
    let owner = owner_of(&me.access(&zip).await);
    let private = me.allow(&zip, &[(0, FULL, &owner), (0, 0, EVERYONE)]).await;
    a_save_into_a_zip_lands_and_undoes(session, &*archive).await;
    let now = me.access(&zip).await;
    assert!(now.grants_same_access_as(&private), "{now:?}");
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

/// testuser edits `site.conf` on `share`, in a folder otheruser may change too.
async fn testusers(share: &str, what: &str) -> (SaveSession, Account, Account) {
    let session = session_on(volume_on(share, ACL_PORT, "testuser").await, what).await;
    let mut me = Account::on(share, ACL_PORT, "testuser").await;
    let folder = on_the_share(&session, "");
    let folder = folder.trim_end_matches('/');
    if share != "noacls" {
        me.allow(folder, &[(0, FULL, EVERYONE)]).await;
    }
    let them = Account::on(share, ACL_PORT, "otheruser").await;
    (session, me, them)
}

async fn owner_sid(me: &mut Account, session: &SaveSession) -> Vec<u8> {
    owner_of(&me.access(&on_the_share(session, FILE)).await)
}

/// The other account couldn't read it before, and can't after.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "Requires smb2's smb-acl container and CMDR_SMB_ACL_FIXTURE=1 (see this file's header)"]
async fn smb_acl_a_saved_private_file_keeps_the_other_account_out() {
    if acl_fixture_not_requested() {
        return;
    }
    for share in ["modes", "acls"] {
        let (session, mut me, mut them) = testusers(share, "acl-private").await;
        let path = on_the_share(&session, FILE);
        assert!(them.may_read(&path).await, "{share}: open to them at first");
        let owner = owner_sid(&mut me, &session).await;
        me.allow(&path, &[(0, FULL, &owner), (0, 0, EVERYONE)]).await;
        assert!(!them.may_read(&path).await, "{share}");

        let saved = landed(session.save(FILE, b"mine", session.look(FILE).await).await);

        assert!(!saved.unsure.any(), "{share}");
        assert_eq!(session.read(FILE).await, b"mine");
        assert!(!them.may_read(&path).await, "{share}: still kept out");
        session.end().await;
    }
}

/// The folder gives every new file to everybody and keeps its owner from changing that, so the
/// private file can't stay private: refused, with nothing uploaded. The copy beside it lands.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "Requires smb2's smb-acl container and CMDR_SMB_ACL_FIXTURE=1 (see this file's header)"]
async fn smb_acl_a_save_that_would_open_the_file_up_is_refused() {
    if acl_fixture_not_requested() {
        return;
    }
    let (session, mut me, mut them) = testusers("acls", "acl-refused").await;
    let path = on_the_share(&session, FILE);
    let owner = owner_sid(&mut me, &session).await;
    let private = me.allow(&path, &[(0, FULL, &owner)]).await;
    let folder = path.trim_end_matches(FILE).trim_end_matches('/').to_owned();
    let entries: [(u8, u32, &[u8]); 3] = [
        (0, FULL, &owner),
        (HANDED_DOWN, FULL & !WRITE_DAC, OWNER_RIGHTS),
        (HANDED_DOWN, FULL & !WRITE_DAC, EVERYONE),
    ];
    me.allow(&folder, &entries).await;

    let outcome = session.save(FILE, b"mine", session.look(FILE).await).await;

    assert!(
        matches!(outcome, SaveOutcome::Refused(SaveRefusal::AccessWouldChange)),
        "{outcome:?}"
    );
    assert_eq!(session.read(FILE).await, ORIGINAL);
    assert!(me.access(&path).await.grants_same_access_as(&private));
    assert_eq!(session.names().await, [FILE], "nothing beside it");

    let copy = landed(session.save_beside(FILE, b"mine").await);
    assert!(copy.unsure.access, "the person hears that it's open to others");
    assert!(them.may_read(&on_the_share(&session, "site (my edit).conf")).await);
    session.end().await;
}

/// otheruser may change the file and not see who else may: the save lands, with a word about it.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "Requires smb2's smb-acl container and CMDR_SMB_ACL_FIXTURE=1 (see this file's header)"]
async fn smb_acl_a_file_whose_list_is_hidden_is_saved_and_said_to_be_unsure() {
    if acl_fixture_not_requested() {
        return;
    }
    let (session, mut me, _) = testusers("acls", "acl-hidden").await;
    let path = on_the_share(&session, FILE);
    let owner = owner_sid(&mut me, &session).await;
    me.allow(&path, &[(0, FULL, &owner), (0, FULL & !READ_CONTROL, EVERYONE)])
        .await;
    let other: Arc<dyn Volume> = Arc::new(volume_on("acls", ACL_PORT, "otheruser").await);
    let theirs = session.served_by(other);

    let saved = landed(theirs.save(FILE, b"theirs", theirs.look(FILE).await).await);

    assert!(saved.unsure.access);
    assert_eq!(theirs.read(FILE).await, b"theirs");
    theirs.end().await;
}

/// A save by a colleague changes the owner, and nothing about who may open it. ❗ So no note, or
/// every save on a shared NAS had one.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "Requires smb2's smb-acl container and CMDR_SMB_ACL_FIXTURE=1 (see this file's header)"]
async fn smb_acl_a_colleagues_saves_change_the_owner_and_raise_no_alarm() {
    if acl_fixture_not_requested() {
        return;
    }
    for share in ["modes", "acls"] {
        let (session, mut me, _) = testusers(share, "acl-colleague").await;
        let path = on_the_share(&session, FILE);
        let owner = owner_sid(&mut me, &session).await;
        me.allow(&path, &[(0, FULL, &owner), (0, READ, EVERYONE)]).await;
        let other: Arc<dyn Volume> = Arc::new(volume_on(share, ACL_PORT, "otheruser").await);
        let theirs = session.served_by(other);

        let first = landed(theirs.save(FILE, b"theirs", theirs.look(FILE).await).await);
        assert!(first.owner_changed && !first.unsure.any(), "{share}: {first:?}");
        let second = landed(theirs.save(FILE, b"theirs again", first.look).await);
        assert!(!second.owner_changed && !second.unsure.any(), "{share}: {second:?}");
        assert_eq!(theirs.read(FILE).await, b"theirs again");
        theirs.end().await;
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "Requires smb2's smb-acl container and CMDR_SMB_ACL_FIXTURE=1 (see this file's header)"]
async fn smb_acl_a_share_that_keeps_no_lists_says_nothing() {
    if acl_fixture_not_requested() {
        return;
    }
    let (session, _, _) = testusers("noacls", "acl-none").await;
    let saved = landed(session.save(FILE, b"mine", session.look(FILE).await).await);
    assert!(!saved.unsure.any() && !saved.owner_changed);
    assert_eq!(session.read(FILE).await, b"mine");
    session.end().await;
}

/// The same on a real NAS, whose firmware may bring an ACL module no fixture has: by hand only, as
/// `smb_save_back_test.rs`'s `nas_saves_*` cell says, with its variables. It makes and removes two
/// folders of its own.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "needs a real NAS, named by SMB2_TEST_NAS_* and CMDR_TEST_NAS_FOLDER"]
async fn nas_private_files_and_zips_stay_private() {
    let env = |name: &str| std::env::var(name).unwrap_or_else(|_| panic!("{name} isn't set"));
    let (host, share) = (env("SMB2_TEST_NAS_HOST"), env("SMB2_TEST_NAS_SHARE"));
    let (user, password) = (env("SMB2_TEST_NAS_USER"), env("SMB2_TEST_NAS_PASSWORD"));
    let within = PathBuf::from(env("CMDR_TEST_NAS_FOLDER"));
    let id = cmdr_fs::volume::smb_volume_id(&host, 445, &share);
    let connected = connect_smb_volume(
        "nas",
        MountAnchor::at_share_root(TEST_MOUNT_ROOT),
        &id,
        SmbConnectionParams::new(&host, &share, 445, Some(&user), Some(&password)),
        suite_host::volume_host(),
    );
    let volume: Arc<dyn Volume> = Arc::new(connected.await.expect("the NAS answers"));
    let mut me = Account::at(&format!("{host}:445"), &share, &user, &password).await;
    let session = async |what: &str| {
        let dir = within.join(what);
        let made = volume.create_directory(&place_on(&*volume, &dir)).await;
        made.expect("a folder of its own");
        session_over(Arc::clone(&volume), dir, what).await
    };

    let files = session("access-files").await;
    let plain = landed(files.save(FILE, b"plain", files.look(FILE).await).await);
    assert!(
        !plain.unsure.any() && !plain.owner_changed,
        "a file with its folder's access: {plain:?}"
    );
    stays_private(&files, &mut me).await;
    files.end().await;
    let zip = session("access-zip").await;
    a_zip_stays_private(&zip, &mut me).await;
    zip.end().await;
}
