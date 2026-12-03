//! The depth backstop every network walk shares (`walk_descends`).
//!
//! Samba lists a folder link as a plain folder, so `loop -> ..` on a share looks
//! like any folder and the walk queues the same folder one level deeper, lap after
//! lap. Where the row names a node, the walk catches that on the first lap
//! (`walk_loops.rs`); where it names none, depth is what ends it:
//! `cmdr_fs::volume::descent::MAX_WALK_DEPTH` levels below the volume's root.

use super::*;
use cmdr_fs::entry::ListedNode;
use cmdr_fs::file_identity::FileId;
use cmdr_fs::volume::descent::{Descent, MAX_WALK_DEPTH};

fn folder_at_depth(depth: usize) -> AppPathBuf {
    let text = format!("/{}", vec!["loop"; depth].join("/"));
    AppPathBuf::parse(&text, cmdr_fs::app_path::PathFlavor::Posix).expect("an absolute app path")
}

#[test]
fn a_walk_stops_past_the_depth_backstop() {
    let vol = InMemoryVolume::with_entries("Test", vec![]);
    let here = Descent::root(None);

    assert!(walk_descends(&vol, &here, &folder_at_depth(MAX_WALK_DEPTH), "loop", false, None).is_some());
    assert!(
        walk_descends(&vol, &here, &folder_at_depth(MAX_WALK_DEPTH + 1), "loop", false, None).is_none(),
        "a folder past the backstop is listed, never walked"
    );
}

#[test]
fn a_folder_whose_node_was_checked_goes_in_at_any_depth() {
    let vol = InMemoryVolume::with_entries("Test", vec![]);
    let here = Descent::root(Some(FileId::from_stored(7, 1)));

    assert!(
        walk_descends(
            &vol,
            &here,
            &folder_at_depth(MAX_WALK_DEPTH + 10),
            "loop",
            false,
            Some(ListedNode::InFolder(2))
        )
        .is_some(),
        "a real tree runs deeper than any loop needs to be caught at"
    );
}
