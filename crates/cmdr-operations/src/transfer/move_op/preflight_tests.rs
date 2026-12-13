//! The pre-flight's Locked answers when a folder's ACLs are read in bulk (#1968).

use cmdr_fs::metadata::RemovalLock;
use cmdr_fs::testing::metadata_fixture::MetadataFixture;

use super::{BULK_ACLS_FROM, folders_worth_a_bulk_read, gather, read_folder_acls};
use crate::types::TransferLeaves;

/// A folder of plain files, big enough for the bulk read, plus a Locked one and one an
/// ACL denies removing: each reads exactly as its one-by-one read would.
#[test]
fn a_big_folder_read_in_bulk_still_finds_every_lock() {
    let fixture = MetadataFixture::new("move_preflight_bulk_acls");
    let mut sources: Vec<_> = (0..BULK_ACLS_FROM)
        .map(|i| {
            let path = fixture.join(format!("plain-{i:04}.txt"));
            std::fs::write(&path, b"").expect("a fixture file");
            path
        })
        .collect();
    let locked = fixture.locked_file("locked.txt");
    let acl = fixture.deny_delete_file("acl.txt");
    sources.push(locked.clone());
    sources.push(acl.clone());
    let dest = fixture.join("dest");
    std::fs::create_dir(&dest).expect("the destination");

    let folder = locked.parent().expect("the fixture folder");
    assert!(
        read_folder_acls(folders_worth_a_bulk_read(&sources), &|| false).contains_key(folder),
        "the folder takes the bulk read"
    );
    assert!(
        folders_worth_a_bulk_read(&sources[..BULK_ACLS_FROM - 1]).is_empty(),
        "fewer sources ask one by one"
    );

    let gathered = gather(&sources, &dest, &TransferLeaves::default(), None).expect("no stop without a pre-flight");

    let lock_of = |path: &std::path::Path| {
        gathered
            .iter()
            .find(|source| source.entry.path == path)
            .map(|source| source.lock)
            .expect("gathered")
    };
    assert_eq!(lock_of(&locked), RemovalLock::Locked);
    assert_eq!(
        lock_of(&acl),
        RemovalLock::Locked,
        "an ACL's deny is found without a per-item read"
    );
    assert!(
        gathered
            .iter()
            .filter(|source| source.entry.path != locked && source.entry.path != acl)
            .all(|source| source.lock == RemovalLock::Free)
    );
}
