//! `LinkFollow` on a real filesystem: the Full Disk Access gate (a protected target is never
//! followed), the bound (a stalled follow stops the listing's following), and the unchanged
//! answers (a link to a folder is a folder; a link to a file or a broken one is not).

use std::path::Path;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};

use cmdr_fs::testing::{TestDir, can_create_symlinks, symlink};

use super::{LinkFollow, stat_is_dir};

pub(super) static FOLLOWS: AtomicUsize = AtomicUsize::new(0);

fn hanging_stat(_path: &Path) -> bool {
    FOLLOWS.fetch_add(1, Ordering::SeqCst);
    // allowed-test-sleep: the stalled stat the bound exists for
    std::thread::sleep(Duration::from_secs(30));
    true
}

pub(super) fn scratch_with_links() -> Option<TestDir> {
    if !can_create_symlinks() {
        return None;
    }
    let dir = TestDir::new("link_follow");
    std::fs::create_dir(dir.join("folder")).unwrap();
    std::fs::write(dir.join("file.txt"), "x").unwrap();
    symlink(dir.join("folder"), dir.join("to-folder")).unwrap();
    symlink(dir.join("file.txt"), dir.join("to-file")).unwrap();
    symlink(dir.join("gone"), dir.join("broken")).unwrap();
    Some(dir)
}

#[test]
fn a_link_to_a_folder_is_a_folder_and_a_file_or_broken_link_is_not() {
    let Some(dir) = scratch_with_links() else { return };
    for fda_pending in [false, true] {
        let follow = LinkFollow::with_stat(fda_pending, stat_is_dir);
        assert!(follow.target_is_dir(&dir.join("to-folder")), "pending={fda_pending}");
        assert!(!follow.target_is_dir(&dir.join("to-file")), "pending={fda_pending}");
        assert!(!follow.target_is_dir(&dir.join("broken")), "pending={fda_pending}");
    }
}

#[test]
fn a_chain_of_links_to_a_folder_still_resolves_while_the_question_is_open() {
    let Some(dir) = scratch_with_links() else { return };
    symlink(dir.join("to-folder"), dir.join("hop-two")).unwrap();
    symlink("hop-two", dir.join("hop-three")).unwrap();
    let follow = LinkFollow::with_stat(true, stat_is_dir);
    assert!(follow.target_is_dir(&dir.join("hop-three")));
}

#[test]
fn a_link_loop_lists_as_not_a_folder() {
    let Some(dir) = scratch_with_links() else { return };
    symlink(dir.join("loop-b"), dir.join("loop-a")).unwrap();
    symlink(dir.join("loop-a"), dir.join("loop-b")).unwrap();
    let follow = LinkFollow::with_stat(true, stat_is_dir);
    assert!(!follow.target_is_dir(&dir.join("loop-a")));
}

#[test]
fn a_stalled_follow_costs_one_budget_and_stops_the_listings_following() {
    let Some(dir) = scratch_with_links() else { return };
    FOLLOWS.store(0, Ordering::SeqCst);
    let follow = LinkFollow::with_stat(false, hanging_stat);
    let started = Instant::now();
    assert!(!follow.target_is_dir(&dir.join("to-folder")));
    assert!(!follow.target_is_dir(&dir.join("to-file")));
    assert!(!follow.target_is_dir(&dir.join("broken")));
    assert!(
        started.elapsed() < Duration::from_secs(5),
        "bounded: {:?}",
        started.elapsed()
    );
    assert_eq!(
        FOLLOWS.load(Ordering::SeqCst),
        1,
        "only the first link reached the stalled stat"
    );
}

/// The gate's whole point, where a privacy rule exists to be named.
#[cfg(target_os = "macos")]
mod protected {
    use std::future::Future;
    use std::path::Path;
    use std::pin::Pin;
    use std::sync::Arc;
    use std::sync::atomic::Ordering;

    use cmdr_fs::app_path::{AppPath, AppPathBuf};
    use cmdr_fs::entry::FileEntry;
    use cmdr_fs::testing::symlink;
    use cmdr_fs::volume::DirectoryChange;
    use cmdr_fs::volume::host::VolumeHost;
    use cmdr_fs::volume::host::listings::ListingHost;

    use super::super::{LinkFollow, stat_is_dir};
    use super::{FOLLOWS, scratch_with_links};
    use crate::reading::list_directory_core;

    /// A host whose Full Disk Access question is on screen.
    struct PendingListings;

    impl ListingHost for PendingListings {
        fn directory_changed(&self, _volume_id: &str, _parent_path: &AppPath, _change: DirectoryChange) {}
        fn authoritative_listing(&self, _volume_id: &str, _path: &AppPath) -> Option<Vec<FileEntry>> {
            None
        }
        fn volumes_with_open_listings(&self, _volume_id_prefix: &str) -> Vec<String> {
            Vec::new()
        }
        fn open_listing_paths(&self, _volume_id: &str) -> Vec<AppPathBuf> {
            Vec::new()
        }
        fn refresh_archive_listings<'a>(
            &'a self,
            _volume_id: &'a str,
            _archive_path: &'a AppPath,
        ) -> Pin<Box<dyn Future<Output = ()> + Send + 'a>> {
            Box::pin(async {})
        }
        fn full_disk_access_pending(&self) -> bool {
            true
        }
    }

    fn counting_stat(path: &Path) -> bool {
        FOLLOWS.fetch_add(1, Ordering::SeqCst);
        stat_is_dir(path)
    }

    /// A link into a protected place is never followed, directly or through another link or a
    /// folder link, and the follow's `stat` isn't even asked.
    #[test]
    fn a_link_into_a_protected_place_is_never_followed_while_the_question_is_open() {
        let Some(dir) = scratch_with_links() else { return };
        let home = dirs::home_dir().expect("a home folder");
        // Neither place needs to exist: the gate refuses by name, before anything looks at it.
        symlink(home.join("Library/Messages"), dir.join("to-messages")).unwrap();
        symlink(dir.join("to-messages"), dir.join("via-link")).unwrap();
        symlink(home.join("Documents"), dir.join("docs-dir")).unwrap();
        symlink("docs-dir/inner", dir.join("via-folder-link")).unwrap();

        FOLLOWS.store(0, Ordering::SeqCst);
        let follow = LinkFollow::with_stat(true, counting_stat);
        for name in ["to-messages", "via-link", "via-folder-link"] {
            assert!(!follow.target_is_dir(&dir.join(name)), "{name}");
        }
        assert_eq!(FOLLOWS.load(Ordering::SeqCst), 0, "nothing was followed");

        // And through a whole listing: the links list as links, not folders.
        let host = VolumeHost::builder().listings(Arc::new(PendingListings)).build();
        let entries = list_directory_core(&dir, host.listings()).unwrap();
        for name in ["to-messages", "via-link", "via-folder-link"] {
            let entry = entries.iter().find(|e| &*e.name.wire() == name).expect(name);
            assert!(
                entry.is_symlink && !entry.is_directory,
                "{name}: a link of unknown kind"
            );
        }
        let to_folder = entries.iter().find(|e| &*e.name.wire() == "to-folder").unwrap();
        assert!(
            to_folder.is_directory,
            "a link to an allowed folder still shows as a folder"
        );
    }
}
