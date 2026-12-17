//! The order a Change attributes walk writes in, against a volume that enforces folder access
//! the way a POSIX kernel does for a non-root owner (`TestVolume::access_checked`): a folder
//! whose change revokes its owner's access is written after its contents, one that grants it
//! before them (then listed), the journal's `seq` is that write order, and the undo
//! (`seq DESC`) is access-safe too. `DETAILS.md` § "Access order".

use cmdr_fs::ignore_poison::IgnorePoison;
use cmdr_fs::metadata::BitChange;

use super::AttributesInside::Both;
use super::test_support::*;

/// `/tree` (`folder`) holding `a.txt` and `b.txt` (`file`), the folder set last so the files
/// are reachable while they're set.
async fn tree_at(rig: &Rig, folder: u32, file: u32) {
    rig.dir("/tree", 0o755).await;
    rig.file("/tree/a.txt", file).await;
    rig.file("/tree/b.txt", file).await;
    rig.set_mode("/tree", folder).await;
}

fn paths(rows: &[(String, u32, u32)]) -> Vec<&str> {
    rows.iter().map(|(path, ..)| path.as_str()).collect()
}

/// `go-rwx` keeps the owner's way in: files first, the folder after, like any folder.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_change_that_keeps_access_writes_the_contents_first() {
    let rig = Rig::access_checked();
    tree_at(&rig, 0o755, 0o644).await;

    let ran = rig
        .run(&["/tree"], config(mode_change(0o077, BitChange::Off), Some(Both)))
        .await;

    assert_eq!(
        paths(&rig.mode_rows(&ran.id)),
        ["/tree/a.txt", "/tree/b.txt", "/tree"],
        "seq is the write order"
    );
    assert_eq!(rig.mode("/tree").await, 0o700);
    assert_eq!(rig.mode("/tree/a.txt").await, 0o600);
}

/// `u-rwx` revokes the owner's access: written after its contents, the folder would have
/// locked the walk out of them. The undo gives the folder its access back first.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_change_that_revokes_access_writes_the_folder_last_and_undoes_it_first() {
    let rig = Rig::access_checked();
    tree_at(&rig, 0o755, 0o644).await;

    let ran = rig
        .run(&["/tree"], config(mode_change(0o777, BitChange::Off), Some(Both)))
        .await;

    assert_eq!(ran.complete().attribute_skips, None, "every item was reachable");
    assert_eq!(paths(&rig.mode_rows(&ran.id)), ["/tree/a.txt", "/tree/b.txt", "/tree"]);
    assert_eq!(rig.mode("/tree").await, 0o000);

    let undo = rig.undo(&ran.id).await;

    assert_eq!((undo.restored, undo.skipped), (3, 0), "{undo:?}");
    assert_eq!(rig.mode("/tree").await, 0o755);
    assert_eq!(rig.mode("/tree/a.txt").await, 0o644);
}

/// `u+rwx` on a `000` tree the scan couldn't list: the folder is written FIRST, then listed,
/// and what it held changes too, raising the totals. The undo locks it again only after
/// putting its contents back.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_change_that_grants_access_opens_the_folder_first_then_reaches_inside() {
    let rig = Rig::access_checked();
    tree_at(&rig, 0o000, 0o000).await;

    let ran = rig
        .run(&["/tree"], config(mode_change(0o700, BitChange::On), Some(Both)))
        .await;

    assert_eq!(
        rig.mode_rows(&ran.id),
        [
            ("/tree".into(), 0o000, 0o700),
            ("/tree/a.txt".into(), 0o000, 0o700),
            ("/tree/b.txt".into(), 0o000, 0o700),
        ]
    );
    let complete = ran.complete();
    assert_eq!(complete.files_processed, 3, "the items found inside joined the totals");
    assert_eq!(complete.attribute_skips, None);
    let raised_to = ran
        .events
        .progress
        .lock_ignore_poison()
        .iter()
        .map(|e| e.files_total)
        .max();
    assert_eq!(raised_to, Some(3));

    let undo = rig.undo(&ran.id).await;

    assert_eq!((undo.restored, undo.skipped), (3, 0), "{undo:?}");
    assert_eq!(rig.mode("/tree").await, 0o000);
    assert_eq!(rig.mode("/tree/a.txt").await, 0o000);
}

/// A folder still closed after its own change (a change that doesn't open it): what's
/// inside stays as it was, counted once as unreadable.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_folder_that_stays_closed_counts_its_contents_unreadable() {
    let rig = Rig::access_checked();
    tree_at(&rig, 0o000, 0o000).await;

    let ran = rig
        .run(&["/tree"], config(mode_change(0o004, BitChange::On), Some(Both)))
        .await;

    assert_eq!(rig.mode("/tree").await, 0o004);
    assert_eq!(rig.mode("/tree/a.txt").await, 0o000);
    assert_eq!(ran.complete().attribute_skips.map(|s| s.unreadable), Some(1));
}
