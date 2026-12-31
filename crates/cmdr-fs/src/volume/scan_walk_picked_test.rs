//! Many items picked in one folder, counted off one listing of it.

use super::*;

/// A folder of `count` loose files, a subfolder of one file, and a link, all picked.
fn loose_files(count: usize) -> (FakeTree, Vec<AppPathBuf>) {
    let names: Vec<String> = (0..count).map(|i| format!("f{i}.txt")).collect();
    let mut children: Vec<(&str, bool, u64)> = names.iter().map(|name| (name.as_str(), false, 10)).collect();
    children.push(("sub", true, 0));
    let mut tree = FakeTree::new()
        .with_dir("/loose", &children)
        .with_dir("/loose/sub", &[("in.txt", false, 5)])
        .with_symlinked_dir("/loose", "way");
    // The link's own stat follows it to a file, which its row can't say.
    tree.files.insert("/loose/way".into(), 7);
    tree.rows_answer = true;
    let picked = names.iter().map(String::as_str).chain(["sub", "way"]);
    let paths = picked.map(|name| app(&format!("/loose/{name}"))).collect();
    (tree, paths)
}

fn app(text: &str) -> AppPathBuf {
    AppPathBuf::parse(text, crate::app_path::PathFlavor::Posix).expect("an app path")
}

#[tokio::test]
async fn many_picked_items_of_one_folder_come_off_one_listing_of_it() {
    let (tree, paths) = loose_files(ONE_LISTING_FROM);
    let from_rows = scan_trees(&tree, &paths, &ScanBoundary::silent()).await.expect("scans");
    assert_eq!(tree.listings_of("/loose"), 1);
    assert_eq!(
        *tree.statted.lock_ignore_poison(),
        ["/loose/way"],
        "a row can't speak for a link"
    );

    let (mut one_by_one, _) = loose_files(ONE_LISTING_FROM);
    one_by_one.rows_answer = false;
    let asked = scan_trees(&one_by_one, &paths, &ScanBoundary::silent())
        .await
        .expect("scans");
    assert_eq!(
        one_by_one.listings_of("/loose"),
        0,
        "a backend that says nothing is asked about each"
    );
    assert_eq!(from_rows.per_path.len(), paths.len());
    for ((path, row), (_, stat)) in from_rows.per_path.iter().zip(&asked.per_path) {
        assert_eq!(
            (
                row.file_count,
                row.dir_count,
                row.total_bytes,
                row.top_level_is_directory
            ),
            (
                stat.file_count,
                stat.dir_count,
                stat.total_bytes,
                stat.top_level_is_directory
            ),
            "{path:?}"
        );
        if !row.top_level_is_directory {
            assert_eq!(row.top_level_modified_at, stat.top_level_modified_at, "{path:?}");
        }
    }
    assert_eq!(from_rows.aggregate.total_bytes, asked.aggregate.total_bytes);
}

#[tokio::test]
async fn a_few_picked_items_are_asked_about_one_by_one() {
    let (tree, paths) = loose_files(ONE_LISTING_FROM);
    let few = &paths[..ONE_LISTING_FROM - 1];
    scan_trees(&tree, few, &ScanBoundary::silent()).await.expect("scans");
    assert_eq!(tree.listings_of("/loose"), 0);
    assert_eq!(tree.statted.lock_ignore_poison().len(), few.len());
}

/// A folder may let its files be read and not be listed, and a picked file may be gone.
#[tokio::test]
async fn what_the_listing_does_not_answer_is_asked_by_itself() {
    let (mut tree, paths) = loose_files(ONE_LISTING_FROM);
    tree.closed.push("/loose".into());
    let files = &paths[..ONE_LISTING_FROM];
    let scanned = scan_trees(&tree, files, &ScanBoundary::silent()).await.expect("scans");
    assert_eq!(scanned.aggregate.file_count, ONE_LISTING_FROM);

    let (tree, mut paths) = loose_files(ONE_LISTING_FROM);
    paths.push(app("/loose/gone.txt"));
    let gone = scan_trees(&tree, &paths, &ScanBoundary::silent()).await;
    assert!(matches!(gone, Err(VolumeError::NotFound(path)) if path == "/loose/gone.txt"));
}
