//! A rescan whose own folder is gone.
//!
//! A big delete floods macOS, which drops events and says so at `/`, where the answer is
//! at most one sweep a day. The removal of the deleted tree's own root can be among the
//! dropped ones, and then nothing else says the tree is gone: the rescans the burst queued
//! inside it find no folder to list, and a walk only reaps what a listing doesn't mention.
//! So the walk that finds nothing asks the disk how far up "nothing" goes (#2020).
//!
//! ❗ A delete needs a definite answer, twice: "not found" for the folder itself, and a
//! whole listing of its parent that doesn't hold it. A permission wall, an I/O error, or a
//! parent that won't list keeps the rows, and so does a parent that isn't the folder the
//! index knows ([`is_the_indexed_folder`]). The drive's own presence and its root are asked
//! last, by the gate every event delete goes through ([`deletes::send_event_batch`]), and
//! the writer looks once more whether the row still sits where the disk was asked.

use std::path::Path;

use rusqlite::Connection;

use super::super::dir_read::{Listing, child_is_absent, read_fs_children};
use crate::indexing::IndexPathSpace;
use crate::indexing::deletes;
use crate::indexing::hold::VolumeWork;
use crate::indexing::metadata::extract_metadata;
use crate::indexing::paths::app_text::{local_path, native_text};
use crate::indexing::paths::path_prefix::compute_parent_path;
use crate::indexing::store::{IndexStore, normalize_for_comparison};
use crate::indexing::writer::{IndexWriter, WriteMessage};
use cmdr_fs::dir_read::lstat_listed;
use cmdr_fs::log_private::LogPrivate;

/// Take the deleted tree `root` was in out of the index, when `root` is gone from disk.
/// Returns how many trees went: one or none.
///
/// Costs one `lstat` for a root that's there, which is nearly all of them. ⚠️ Called when
/// the walk is over: a delete during one could leave its later rows without a parent.
pub(in crate::indexing::reconcile::reconciler) fn reap_a_vanished_root(
    root: &Path,
    space: &IndexPathSpace,
    conn: &Connection,
    writer: &IndexWriter,
    work: &VolumeWork,
) -> u64 {
    let Some(gone) = topmost_missing(&space.absolute(&native_text(root)), &space.volume_root_string()) else {
        return 0;
    };
    // A test's gate: the folder has read as gone, and its parent isn't listed yet.
    #[cfg(test)]
    super::gate::pass(Path::new(&gone));
    // The row before the listing, as every diff reads them.
    let Ok(Some(id)) = space.resolve_abs(conn, &gone) else {
        return 0;
    };
    let Ok(Some(row)) = IndexStore::get_entry_by_id(conn, id) else {
        return 0;
    };
    let parent = compute_parent_path(&gone);
    let Ok(Some(parent_row)) = IndexStore::get_entry_by_id(conn, row.parent_id) else {
        return 0;
    };
    let Some(listing) = local_path(&parent).and_then(|parent| read_fs_children(&parent, space)) else {
        return 0;
    };
    if !confirms_gone(&listing, &row.name) || !is_the_indexed_folder(&parent, parent_row.inode, space) {
        return 0;
    }
    log::debug!(
        "MustScanSubDirs: {} is gone from disk; taking it out of the index",
        LogPrivate::dir_path(&gone)
    );
    let delete = if row.is_directory {
        WriteMessage::DeleteSubtreeById(id)
    } else {
        WriteMessage::DeleteEntryById(id)
    };
    // ❗ The live loop writes beside this thread, so a rename can move the row first, and by
    // id the delete would follow it to a folder that's there. Looked up again on the
    // writer's connection, at the delete's own turn.
    let space_at_its_turn = space.clone();
    let still_there =
        WriteMessage::ResolveThenWrite(Box::new(move |conn| match space_at_its_turn.resolve_abs(conn, &gone) {
            Ok(Some(now)) if now == id => vec![delete],
            _ => Vec::new(),
        }));
    deletes::send_event_batch(vec![still_there], work, space, writer);
    1
}

/// Whether `listing` saw its whole folder and `name` isn't in it. Names compare the way the
/// index matches them, so one whose capitals changed on a case-sensitive drive is there.
fn confirms_gone(listing: &Listing, name: &str) -> bool {
    let name = normalize_for_comparison(name);
    listing.complete
        && !listing
            .children
            .iter()
            .any(|child| normalize_for_comparison(&child.name) == name)
}

/// Whether the folder at `path` is the one the index holds there, by inode. After
/// `mv projects old && mkdir projects` it isn't, until the live loop moves the row: what
/// the new folder lacks is still on disk, in the old one. An index without an inode for it
/// (FAT) can't tell, so it answers yes.
fn is_the_indexed_folder(path: &str, indexed: Option<u64>, space: &IndexPathSpace) -> bool {
    let Some(indexed) = indexed else {
        return true;
    };
    let Some(native) = local_path(path) else {
        return false;
    };
    let on_disk = lstat_listed(&native).ok().and_then(|stat| {
        let (is_dir, is_symlink) = (stat.metadata().is_dir(), stat.metadata().is_symlink());
        extract_metadata(&stat, is_dir, is_symlink).inode
    });
    if on_disk == Some(indexed) {
        return true;
    }
    // A macOS firmlink (`/Applications`, `/Users`) has one inode in its parent's listing,
    // which is where a scan reads it, and another in its own `lstat`.
    let parent = compute_parent_path(path);
    parent != path
        && local_path(&parent)
            .and_then(|parent| read_fs_children(&parent, space))
            .is_some_and(|listing| {
                listing
                    .children
                    .iter()
                    .any(|child| child.snap.inode == Some(indexed) && path.rsplit('/').next() == Some(&child.name))
            })
}

/// The highest folder on the way up from `path` that's missing, with a folder that exists
/// right above it. `None` when `path` is there, when the disk won't say, or when even the
/// volume's root is missing: that's a drive that left or was renamed, ❌ never a deletion.
fn topmost_missing(path: &str, volume_root: &str) -> Option<String> {
    let mut missing: Option<String> = None;
    let mut current = path.to_string();
    loop {
        match lstat_listed(&local_path(&current)?) {
            Ok(stat) if stat.metadata().is_dir() => return missing,
            Ok(_) => return None,
            Err(e) if child_is_absent(&e) => {}
            Err(_) => return None,
        }
        if current == volume_root {
            return None;
        }
        let parent = compute_parent_path(&current);
        if parent.is_empty() || parent == current {
            return None;
        }
        missing = Some(std::mem::replace(&mut current, parent));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::indexing::metadata::MetadataSnapshot;
    use crate::indexing::reconcile::reconciler::dir_read::FsChild;

    fn listing(names: &[&str], complete: bool) -> Listing {
        let children = names
            .iter()
            .map(|name| FsChild {
                name: name.to_string(),
                is_dir: true,
                is_symlink: false,
                snap: MetadataSnapshot {
                    logical_size: None,
                    physical_size: None,
                    modified_at: None,
                    inode: None,
                    nlink: None,
                },
            })
            .collect();
        Listing { children, complete }
    }

    /// A listing that was cut short says nothing about what it didn't reach.
    #[test]
    fn a_listing_cut_short_confirms_nothing() {
        assert!(confirms_gone(&listing(&["kept"], true), "doomed"));
        assert!(!confirms_gone(&listing(&["kept"], false), "doomed"));
        assert!(!confirms_gone(&listing(&["doomed"], true), "doomed"));
    }

    /// A case-sensitive drive answers "not found" for the old capitals of a folder that's
    /// there under new ones, and the index holds the two as one row.
    #[cfg(target_os = "macos")]
    #[test]
    fn a_change_of_capitals_is_not_a_deletion() {
        assert!(!confirms_gone(&listing(&["Doomed"], true), "doomed"));
        assert!(!confirms_gone(&listing(&["cafe\u{301}"], true), "caf\u{e9}"));
    }

    /// `/Users` is a firmlink, and the index may hold either of its two inodes: neither
    /// reads as a folder somebody swapped.
    #[cfg(target_os = "macos")]
    #[test]
    fn a_firmlink_is_the_indexed_folder_by_either_inode() {
        use std::os::unix::fs::MetadataExt;
        let space = IndexPathSpace::root();
        let listed = read_fs_children(Path::new("/"), &space)
            .unwrap()
            .children
            .into_iter()
            .find(|child| child.name == "Users")
            .and_then(|child| child.snap.inode);
        let stated = std::fs::symlink_metadata("/Users").unwrap().ino();
        assert!(is_the_indexed_folder("/Users", listed, &space));
        assert!(is_the_indexed_folder("/Users", Some(stated), &space));
        assert!(!is_the_indexed_folder("/Users", Some(1), &space));
    }

    /// Only "not found" climbs, and a volume whose own root is missing has left: neither a
    /// locked folder nor a gone drive names a deleted tree.
    #[cfg(unix)]
    #[test]
    fn only_a_missing_folder_under_a_present_root_is_topmost() {
        use std::os::unix::fs::PermissionsExt;
        let base = tempfile::tempdir().unwrap();
        let at = |relative: &str| native_text(&base.path().join(relative)).into_owned();
        std::fs::create_dir_all(base.path().join("drive/locked")).unwrap();
        let set_mode = |mode| {
            std::fs::set_permissions(at("drive/locked"), std::fs::Permissions::from_mode(mode)).unwrap();
        };

        assert_eq!(topmost_missing(&at("drive/a/b"), &at("drive")), Some(at("drive/a")));
        assert_eq!(topmost_missing(&at("left/a/b"), &at("left")), None);
        set_mode(0o000);
        let behind_a_lock = topmost_missing(&at("drive/locked/a/b"), &at("drive"));
        set_mode(0o755);
        assert_eq!(behind_a_lock, None);
    }
}
