//! How one stamp judges a file: which saves show, and which files can't show one.

use super::*;

fn at(seconds: u64) -> SystemTime {
    UNIX_EPOCH + Duration::from_secs(seconds)
}

const READ_AT: u64 = 1_700_000_000;

fn listed(size: u64, modified_at: Option<u64>) -> Look {
    let mut entry = FileEntry::test_row("a.txt", "/a.txt", false, false);
    entry.size = Some(size);
    entry.modified_at = modified_at;
    Look::of_listed(&entry)
}

fn local(modified: SystemTime, changed: Option<(i64, i64)>) -> Look {
    Look::Local(LocalStamp {
        size: 4,
        modified: Some(modified),
        node: None,
        changed,
        sidecar: None,
        flags: UserFlags::NONE,
    })
}

#[test]
fn a_listed_file_that_looks_the_same_is_unchanged() {
    let look = listed(4, Some(READ_AT - 3600));
    assert_eq!(Stamp::new(look, at(READ_AT)).judge(&look), Verdict::Unchanged);
}

#[test]
fn another_size_or_date_is_a_change() {
    let stamp = Stamp::new(listed(4, Some(READ_AT - 3600)), at(READ_AT));
    assert_eq!(stamp.judge(&listed(5, Some(READ_AT - 3600))), Verdict::Changed);
    assert_eq!(stamp.judge(&listed(4, Some(READ_AT))), Verdict::Changed);
    assert_eq!(stamp.judge(&listed(4, None)), Verdict::Changed);
}

/// No date (some phones), or the 0 a server fills in for one: a same-size save
/// would look identical, so the file isn't vouched for.
#[test]
fn a_file_without_a_date_is_never_vouched_for() {
    for missing in [None, Some(0)] {
        let look = listed(4, missing);
        assert_eq!(Stamp::new(look, at(READ_AT)).judge(&look), Verdict::Unproven);
        assert_eq!(
            Stamp::new(look, at(READ_AT)).judge(&listed(5, missing)),
            Verdict::Changed,
            "another size is still a change"
        );
    }
}

/// A whole-second date from the moment of the read: a second save inside that
/// second leaves it as it was.
#[test]
fn a_file_saved_right_before_the_read_is_not_vouched_for() {
    for seconds in [READ_AT - 9, READ_AT, READ_AT + 60] {
        let look = listed(4, Some(seconds));
        assert_eq!(
            Stamp::new(look, at(READ_AT)).judge(&look),
            Verdict::Unproven,
            "dated {seconds}"
        );
    }
}

/// FAT keeps two-second dates, APFS nanoseconds: the wait each needs differs.
#[test]
fn a_local_date_settles_by_how_fine_it_is() {
    let coarse = local(at(READ_AT - 1), None);
    assert_eq!(Stamp::new(coarse, at(READ_AT)).judge(&coarse), Verdict::Unproven);
    let settled = local(at(READ_AT - 2), None);
    assert_eq!(Stamp::new(settled, at(READ_AT)).judge(&settled), Verdict::Unchanged);
    let fine = local(at(READ_AT - 1) + Duration::from_nanos(123_456_789), None);
    assert_eq!(Stamp::new(fine, at(READ_AT)).judge(&fine), Verdict::Unchanged);
    let same_tick = local(at(READ_AT) - Duration::from_nanos(1_234_567), None);
    assert_eq!(Stamp::new(same_tick, at(READ_AT)).judge(&same_tick), Verdict::Unproven);
}

/// `rsync -t` and `cp -p` put the old date back; the change time still moves.
#[test]
fn a_save_that_puts_the_old_date_back_is_a_change() {
    let modified = at(READ_AT - 3600);
    let stamp = Stamp::new(local(modified, Some((1, 0))), at(READ_AT));
    assert_eq!(stamp.judge(&local(modified, Some((2, 0)))), Verdict::Changed);
    let hard_linked = Stamp::new(local(modified, None), at(READ_AT));
    assert_eq!(
        hard_linked.judge(&local(modified, Some((2, 0)))),
        Verdict::Unchanged,
        "a change time that can move without a save proves nothing"
    );
}

/// A tag on a FAT stick, where every `._name` is 4 kB: the file's own size and dates stay,
/// so only the sidecar's date can show it, and only once that date has settled.
#[test]
fn new_tags_beside_a_file_are_a_change_of_that_file() {
    let tagged = |tagged_at: Option<u64>| {
        let Look::Local(stamp) = local(at(READ_AT - 3600), None) else {
            unreachable!("a local look")
        };
        Look::Local(LocalStamp {
            sidecar: tagged_at.map(|seconds| SidecarStamp {
                size: 4096,
                modified: Some(at(seconds)),
            }),
            ..stamp
        })
    };
    let stamp = |look| Stamp::new(look, at(READ_AT));
    let old = tagged(Some(READ_AT - 3600));
    assert_eq!(stamp(old).judge(&old), Verdict::Unchanged);
    assert_eq!(stamp(old).judge(&tagged(Some(READ_AT + 5))), Verdict::Changed);
    assert_eq!(stamp(tagged(None)).judge(&old), Verdict::Changed, "a first tag");
    let fresh = tagged(Some(READ_AT - 1));
    assert_eq!(stamp(fresh).judge(&fresh), Verdict::Unproven);
}

/// The last look at a file on a server: anything missing from the answer, or a link where the file
/// was, never reads as "the same". Only the node may be missing, which SMB's stat has none of.
#[test]
fn an_answer_with_something_missing_never_lets_a_file_go() {
    let path = AppPathBuf::parse("/a.txt", cmdr_fs::app_path::PathFlavor::Posix).expect("a plain path");
    let mut packed = FileEntry::test_row("a.txt", "/a.txt", false, false);
    packed.size = Some(4);
    packed.modified_at = Some(READ_AT - 3600);
    packed.node_id = Some(ListedNode::InFolder(1));
    let look = Look::of_listed(&packed);
    let original = PackedOriginal {
        path: &path,
        is_directory: false,
        size: 4,
        modified: None,
        look: Some(&look),
    };
    let volume = cmdr_fs::volume::InMemoryVolume::new("Test");
    let state = crate::testing::TestOperations::new().new_operation_state(Duration::ZERO);
    let record = PackedOriginals::of(
        &volume,
        OsJunkFiles::Include,
        ReadFrom::at(at(READ_AT)),
        None,
        std::iter::once((original, None)),
    );
    let judged = |change: fn(&mut FileEntry)| {
        let mut now = packed.clone();
        change(&mut now);
        record.judge_last_look(&state, &volume, &path, &now)
    };
    assert_eq!(judged(|_| {}), Verdict::Unchanged);
    assert_eq!(judged(|now| now.node_id = None), Verdict::Unchanged);
    assert_eq!(
        judged(|now| now.node_id = Some(ListedNode::InFolder(2))),
        Verdict::Changed
    );
    assert_eq!(judged(|now| now.size = None), Verdict::Changed);
    assert_eq!(judged(|now| now.modified_at = None), Verdict::Changed);
    assert_eq!(judged(|now| now.modified_at = Some(0)), Verdict::Changed);
    assert_eq!(judged(|now| now.is_symlink = true), Verdict::Changed);
    assert_eq!(judged(|now| now.is_directory = true), Verdict::Changed);
}

fn record_of(files: usize) -> PackedOriginals {
    let volume = cmdr_fs::volume::InMemoryVolume::new("Test");
    let paths: Vec<AppPathBuf> = (0..files)
        .map(|file| AppPathBuf::parse(&format!("/{file}"), cmdr_fs::app_path::PathFlavor::Posix).expect("a plain path"))
        .collect();
    let originals = paths.iter().map(|path| PackedOriginal {
        path,
        is_directory: false,
        size: 0,
        modified: None,
        look: None,
    });
    PackedOriginals::of(
        &volume,
        OsJunkFiles::Include,
        ReadFrom::at(at(READ_AT)),
        None,
        originals.map(|original| (original, None)),
    )
}

#[test]
fn the_store_drops_its_oldest_records_when_they_get_big_and_always_keeps_the_newest() {
    let store = PackedOriginalsStore::default();
    store.keep_within(&OperationId::from_wire("first"), record_of(1), 10);
    store.keep_within(&OperationId::from_wire("second"), record_of(10), 10);
    assert!(store.of(&OperationId::from_wire("first")).is_none());
    store.keep_within(&OperationId::from_wire("third"), record_of(11), 10);
    assert!(store.of(&OperationId::from_wire("second")).is_none());
    assert!(store.of(&OperationId::from_wire("third")).is_some());
    store.release(&OperationId::from_wire("third"));
    assert!(store.of(&OperationId::from_wire("third")).is_none());
}

/// The delete is permanent, so an item whose data streams couldn't be listed is never taken to have
/// none.
#[test]
fn an_item_that_could_not_list_its_streams_is_not_held() {
    assert!(holds_no_extra_stream(Ok(false)));
    assert!(!holds_no_extra_stream(Ok(true)));
    let refused = std::io::Error::from(std::io::ErrorKind::PermissionDenied);
    assert!(!holds_no_extra_stream(Err(refused)));
}

/// The same, all the way from the disk: nothing opens there, so nothing can say.
#[cfg(target_os = "windows")] // Only NTFS has streams to ask about.
#[test]
fn an_archive_never_vouches_for_an_item_windows_cannot_open() {
    let dir = cmdr_fs::testing::TestDir::new("packed_unreadable");
    assert!(!archive_holds(&dir.join("missing.txt"), UserFlags::NONE, None));
}

/// The sources sit inside a zip on a phone, which answers a stat from what it remembered of the folder. A zip
/// saved a moment ago is another one, and its entries aren't what was packed.
#[tokio::test]
async fn a_source_zip_saved_on_a_phone_a_moment_ago_is_a_change() {
    use cmdr_fs::app_path;

    use crate::remembering_phone_test_support::RememberingPhone;
    use crate::testing::TestOperations;

    let zip = app_path!("/docs/old.zip");
    let inner = Arc::new(cmdr_fs::volume::InMemoryVolume::new("Phone"));
    inner.create_directory(app_path!("/docs")).await.expect("mkdir");
    inner.create_file(zip, b"zip!").await.expect("seed");
    inner.set_modified_at(zip, Some(READ_AT - 3600));
    let phone = RememberingPhone::over(Arc::clone(&inner));
    let state = TestOperations::new().new_operation_state(Duration::ZERO);
    let look = look_at_source_archive(&state, &*phone, zip).await;
    let packed = PackedOriginals::of(
        &*phone,
        OsJunkFiles::Include,
        ReadFrom::at(at(READ_AT)),
        Some((zip.to_owned(), look)),
        std::iter::empty(),
    );
    phone.remember(app_path!("/docs")).await;
    let judged = || judge_source_archive(&state, &*phone, &packed, zip);
    assert_eq!(judged().await, Verdict::Unchanged, "precondition");

    inner.replace_file_from_outside(zip, b"ZIP!".to_vec(), READ_AT);

    assert_eq!(judged().await, Verdict::Changed);
}
