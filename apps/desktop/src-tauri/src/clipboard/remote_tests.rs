//! The entry of files on a server or a phone: what goes on the clipboard for each kind, and what
//! comes off it, honest or made up.

use super::*;
use cmdr_agent_tools::place::{IndexSources, VolumeKind};
use cmdr_fs::testing::test_volume_id;

fn volume(id: &str, name: &str, root: &str, live: bool) -> VolumeFact {
    VolumeFact {
        id: test_volume_id(id),
        name: name.to_string(),
        // ❗ Never what decides: an NFS export and an OS mount share a kind.
        kind: VolumeKind::Network,
        root: root.to_string(),
        live,
        connection_state: None,
        earlier_roots: Vec::new(),
        index: IndexSources::none(&test_volume_id(id)),
        share: None,
    }
}

fn facts(volumes: Vec<VolumeFact>) -> VolumeFacts {
    VolumeFacts {
        volumes,
        mount_areas: Vec::new(),
    }
}

const SFTP: (&str, &str) = (
    "sftp-testnas-local-22-test_user_1-0123456789abcdef",
    "sftp://test_user_1@testnas.local:22/srv/data",
);
const S3: (&str, &str) = (
    "s3-photos-testnas-local-0123456789abcdef",
    "s3://AKIATESTKEY00000000@s3.testnas.local:443/photos",
);

/// One volume per kind the issue names, plus the share kept inside Cmdr.
const KINDS: [(&str, &str); 7] = [
    (
        "mtp-12345678-0123456789abcdef:65537",
        "mtp://mtp-12345678-0123456789abcdef/65537",
    ),
    ("adb-12345678-0123456789abcdef", "adb://12345678/sdcard"),
    SFTP,
    (
        "webdav-testnas-local-443-0123456789abcdef",
        "webdav://test_user_1@testnas.local:443/dav",
    ),
    S3,
    (
        "nfs-export-testnas-local-0123456789abcdef",
        "nfs://testnas.local:2049/export",
    ),
    (
        "smb-testnas-local-445-share-0123456789abcdef",
        "smb-in-app://testnas.local:445/share",
    ),
];

fn connected((id, root): (&str, &str)) -> VolumeFacts {
    facts(vec![
        volume("root", "Macintosh HD", "/", true),
        volume(id, "photos", root, true),
    ])
}

fn carried(volume: (&str, &str), rows: &[&str], intent: ClipboardIntent) -> CarriedFiles {
    let rows: Vec<String> = rows.iter().map(|row| format!("{}/{row}", volume.1)).collect();
    carry(&connected(volume), &test_volume_id(volume.0), &rows, intent).expect("carried")
}

fn placed(facts: &VolumeFacts, entry: &[u8]) -> Result<PlacedFiles, ClipboardFilesError> {
    place(facts, &read(entry)?)
}

#[test]
fn every_kinds_files_come_back_as_the_paths_they_went_as() {
    for (id, root) in KINDS {
        for intent in [ClipboardIntent::Copy, ClipboardIntent::Cut] {
            let files = carried((id, root), &["inbox/a.jpg", "inbox/Ünïcode 🦀"], intent);
            assert_eq!(files.names, ["a.jpg", "Ünïcode 🦀"], "{id}");
            assert_eq!(read(&files.entry).expect("read").intent, intent, "{id}");
            assert_eq!(
                placed(&connected((id, root)), &files.entry),
                Ok(PlacedFiles {
                    volume_id: test_volume_id(id),
                    paths: vec![format!("{root}/inbox/a.jpg"), format!("{root}/inbox/Ünïcode 🦀")],
                }),
                "{id}"
            );
        }
    }
}

/// Every app can read the entry, so it holds no account, host, serial, or access key id.
#[test]
fn the_entry_names_neither_the_server_nor_the_account() {
    for (id, root) in KINDS {
        let entry = carried((id, root), &["a.jpg"], ClipboardIntent::Copy).entry;
        let text = String::from_utf8(entry).expect("JSON");
        for secret in [id, "test_user_1", "testnas", "12345678", "AKIA", "://"] {
            assert!(!text.contains(secret), "{id}: the entry holds {secret:?}: {text}");
        }
    }
}

#[test]
fn two_copies_of_the_same_files_are_two_entries() {
    let entry = || carried(SFTP, &["a"], ClipboardIntent::Cut).entry;
    assert!(EntryMark::of(&entry()) != EntryMark::of(&entry()));
}

#[test]
fn only_rows_of_the_volume_go_on_the_clipboard_and_all_of_them_or_none() {
    let carry_rows = |rows: &[&str]| {
        let rows: Vec<String> = rows.iter().map(|row| (*row).to_string()).collect();
        carry(&connected(SFTP), &test_volume_id(SFTP.0), &rows, ClipboardIntent::Copy).map(|files| files.names)
    };
    let fine = "sftp://test_user_1@testnas.local:22/srv/data/a";
    assert_eq!(carry_rows(&[fine]), Ok(vec!["a".to_string()]));
    for odd in [
        "/Users/test_user_1/a",
        "sftp://test_user_1@othernas.local:22/srv/data/a",
        "sftp://test_user_1@testnas.local:22/srv/data",
        "sftp://test_user_1@testnas.local:22/srv/data-1/a",
        "sftp://test_user_1@testnas.local:22/srv/data/../a",
        "",
    ] {
        assert_eq!(
            carry_rows(&[fine, odd]),
            Err(ClipboardFilesError::NothingToCopy),
            "{odd:?}"
        );
    }
    assert_eq!(carry_rows(&[]), Err(ClipboardFilesError::NothingToCopy));
}

/// Search results outlive the phone they came from.
#[test]
fn a_copy_off_an_unplugged_phone_says_it_is_gone() {
    let rows = vec!["mtp://mtp-1/65537/a".to_string()];
    let gone = carry(
        &connected(SFTP),
        &test_volume_id("mtp-1:65537"),
        &rows,
        ClipboardIntent::Copy,
    );
    assert!(matches!(
        gone,
        Err(ClipboardFilesError::SourceNotConnected { name: None })
    ));
}

#[test]
fn a_source_that_went_away_is_said_by_name_while_cmdr_knows_it() {
    let entry = carried(SFTP, &["a"], ClipboardIntent::Cut).entry;
    let saved = facts(vec![volume(SFTP.0, "photos", SFTP.1, false)]);
    assert_eq!(
        placed(&saved, &entry),
        Err(ClipboardFilesError::SourceNotConnected {
            name: Some("photos".into())
        })
    );
    assert_eq!(
        placed(&connected(S3), &entry),
        Err(ClipboardFilesError::SourceNotConnected { name: None })
    );
}

/// The id is the identity. A drive that came back under another one (a server at a new address, a
/// phone with no serial in another port) can't be proven the same, so nothing is guessed.
#[test]
fn a_volume_under_another_id_is_not_taken_for_it() {
    let entry = carried(SFTP, &["a"], ClipboardIntent::Cut).entry;
    let back = facts(vec![volume(
        "sftp-testnas-local-22-test_user_1-fedcba9876543210",
        "photos",
        SFTP.1,
        true,
    )]);
    assert_eq!(
        placed(&back, &entry),
        Err(ClipboardFilesError::SourceNotConnected { name: None })
    );
}

/// The person edited the server's folder: same id, another root. The files are where they were, or
/// out of the volume's reach, ❌ never the same tail under the new root.
#[test]
fn a_volume_rooted_elsewhere_still_names_the_same_files() {
    let entry = carried(SFTP, &["inbox/a"], ClipboardIntent::Cut).entry;
    let at = |root: &str| facts(vec![volume(SFTP.0, "photos", root, true)]);
    assert_eq!(
        placed(&at("sftp://test_user_1@testnas.local:22/srv"), &entry).map(|files| files.paths),
        Ok(vec![format!("{}/inbox/a", SFTP.1)])
    );
    assert_eq!(
        placed(&at("sftp://test_user_1@testnas.local:22/srv/other"), &entry),
        Err(ClipboardFilesError::UnreadableEntry)
    );
}

/// A share's id is the same once the OS mounts it, but its files then have local paths.
#[test]
fn a_share_the_os_has_mounted_since_is_refused() {
    let share = KINDS[6];
    let entry = carried(share, &["a"], ClipboardIntent::Cut).entry;
    let mounted = facts(vec![volume(share.0, "share", "/Volumes/share", true)]);
    assert_eq!(placed(&mounted, &entry), Err(ClipboardFilesError::UnreadableEntry));
}

/// An entry some other app made up, spelled by hand.
fn forged(volume_id: &str, version: u32, paths: &[&str]) -> Vec<u8> {
    serde_json::to_vec(&serde_json::json!({
        "version": version,
        "nonce": "0",
        "volume": volume_tag(&test_volume_id(volume_id)),
        "mode": "cut",
        "paths": paths,
    }))
    .expect("JSON")
}

#[test]
fn a_forged_path_refuses_the_whole_entry() {
    let fine = "srv/data/a";
    assert!(
        placed(&connected(SFTP), &forged(SFTP.0, 1, &[fine])).is_ok(),
        "the forgery is well made"
    );
    for odd in [
        "",
        "/",
        "/etc/passwd",
        "C:/Users/test_user_1/a",
        "file:///Users/test_user_1/a",
        "sftp://test_user_1@testnas.local:22/srv/data/a",
        "srv/data",
        "srv/data/",
        "srv/data/..",
        "srv/data/../../etc",
        "srv/data/./a",
        "srv/data//a",
        "srv/data-1/a",
        "../srv/data/a",
        "~/a",
    ] {
        assert_eq!(
            placed(&connected(SFTP), &forged(SFTP.0, 1, &[fine, odd])),
            Err(ClipboardFilesError::UnreadableEntry),
            "{odd:?}"
        );
    }
}

/// Every way to point an entry at this computer's own disks.
#[test]
fn a_forged_entry_never_names_a_local_volume() {
    let local = [
        ("root", "/"),
        ("vol-0123-0123456789abcdef", "/Volumes/Stick"),
        ("path-volumes-x-0123456789abcdef", "/Volumes/x"),
        ("cloud-dropbox", "/Users/test_user_1/Library/CloudStorage/Dropbox"),
        ("smb-testnas-local-445-x-0123456789abcdef", "/Volumes/x"),
        ("network", "smb://"),
        ("archive-0123456789abcdef", "/Users/test_user_1/a.zip"),
    ];
    for (id, root) in local {
        assert_eq!(
            placed(&connected((id, root)), &forged(id, 1, &["Users/test_user_1/a"])),
            Err(ClipboardFilesError::UnreadableEntry),
            "{id}"
        );
    }
}

#[test]
fn broken_bytes_and_other_versions_are_refused() {
    let good = forged(SFTP.0, 1, &["srv/data/a"]);
    assert!(read(&good).is_ok());
    let extra = String::from_utf8(good.clone())
        .expect("JSON")
        .replacen('{', r#"{"root":"/","#, 1);
    let broken: [&[u8]; 8] = [
        b"",
        b"null",
        b"{}",
        b"\xff\xfe",
        &good[..good.len() - 1],
        extra.as_bytes(),
        &forged(SFTP.0, 0, &["srv/data/a"]),
        &forged(SFTP.0, 2, &["srv/data/a"]),
    ];
    for bytes in broken {
        assert_eq!(read(bytes).err(), Some(ClipboardFilesError::UnreadableEntry));
    }
    assert!(read(&forged(SFTP.0, 1, &[])).is_err(), "no paths");
}

#[test]
fn an_entry_past_the_limit_is_refused_before_it_is_parsed() {
    let mut bytes = forged(SFTP.0, 1, &["srv/data/a"]);
    // Trailing spaces are fine JSON, so only the size can refuse it.
    bytes.resize(MAX_ENTRY_BYTES, b' ');
    assert!(read(&bytes).is_ok());
    bytes.push(b' ');
    assert_eq!(read(&bytes).err(), Some(ClipboardFilesError::UnreadableEntry));
}
