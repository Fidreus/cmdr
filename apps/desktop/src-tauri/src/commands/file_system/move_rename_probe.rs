//! The Move dialog's "is this move within the local disk a rename?" (#1949), so a move
//! that renames in place starts no scan preview it would never read. The engine's answer:
//! `cmdr_operations`'s `rename_probe.rs`.

use tokio::time::Duration;

use cmdr_fs::deadline::{BlockingBudget, blocking_with_timeout};

use super::expand_tilde;
use super::write_ops::same_root_destination;
use crate::commands::wire_path;

/// A dead mount under the destination's path must never hold the dialog: past this, the
/// answer is "no", and the dialog scans as it always did.
const RENAME_PROBE_TIMEOUT: Duration = Duration::from_secs(2);

/// The dialog re-asks per destination edit (debounced), faster than a dead mount answers: a
/// spent budget answers "no" rather than queue another stuck thread.
static RENAME_PROBES: BlockingBudget = BlockingBudget::new(4);

/// Whether a same-`root` move from `source_folders` (the distinct folders HOLDING the
/// sources, so a 200,000-file selection sends one path) into `destination` (the Move
/// dialog's box, as `move_between_volumes` takes it) renames in place: every folder on the
/// filesystem of the destination's nearest existing folder. A hint: the move still picks
/// its engine per source. `false` on any doubt (an unreadable path, a timeout, a spent
/// budget), which keeps the scan.
#[tauri::command]
#[specta::specta]
pub async fn local_move_is_rename(source_folders: Vec<String>, destination: String) -> bool {
    let Ok(destination) = wire_path::transfer_destination(cmdr_fs::volume::root_volume_id_ref(), destination).await
    else {
        return false;
    };
    let Ok(destination) = same_root_destination(&destination) else {
        return false;
    };
    let expanded: Vec<String> = source_folders.iter().map(|folder| expand_tilde(folder)).collect();
    let Ok(folders) = wire_path::start_paths(expanded.iter().map(String::as_str)) else {
        return false;
    };
    let Some(hold) = RENAME_PROBES.try_hold() else {
        return false;
    };
    blocking_with_timeout(RENAME_PROBE_TIMEOUT, false, move || {
        // Held for as long as the thread runs, a stuck one included.
        let _hold = hold;
        cmdr_operations::local_move_is_rename(&folders, &destination)
    })
    .await
}
