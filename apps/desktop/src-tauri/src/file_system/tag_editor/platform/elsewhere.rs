//! The tag editor on Linux and Windows: Finder tags stop at the Mac, so the commands answer
//! "nothing to do".

use cmdr_fs::deadline::TimedOut;
use cmdr_fs::entry::TagRef;

use super::super::{TagEditRefusal, TagEditReply, TagEditRequest, TagsOnSelection};

/// The `get_tags_on_selection` command. No item here carries a tag.
pub(crate) async fn summarize_for_command(_listing_id: String, paths: Vec<String>) -> TimedOut<TagsOnSelection> {
    TimedOut {
        data: TagsOnSelection {
            item_count: u32::try_from(paths.len()).unwrap_or(u32::MAX),
            unreadable: 0,
            tags: Vec::new(),
        },
        timed_out: false,
    }
}

/// The `edit_tags` command. Nothing to write.
///
/// # Errors
///
/// Never: nothing is checked where nothing is written.
pub(crate) async fn edit_for_command(
    _app: tauri::AppHandle,
    _listing_id: String,
    _paths: Vec<String>,
    _edits: Vec<TagEditRequest>,
) -> Result<TimedOut<TagEditReply>, TagEditRefusal> {
    Ok(TimedOut {
        data: TagEditReply::default(),
        timed_out: false,
    })
}

/// Spotlight is a Mac's: no hits to rename here.
///
/// # Errors
///
/// Always [`SpotlightRefusal::NotHere`].
pub(crate) async fn spotlight_items(
    _volume_id: &str,
    _name: &str,
    _cancel: &tokio_util::sync::CancellationToken,
) -> Result<Vec<cmdr_fs::app_path::AppPathBuf>, super::super::SpotlightRefusal> {
    Err(super::super::SpotlightRefusal::NotHere)
}

/// No registry and no known tags off macOS: a merge takes what the files in scope carry.
pub(crate) fn merge_color(_to: &str, in_scope: Option<u8>) -> Option<u8> {
    in_scope
}

/// No system color tags off macOS.
pub(crate) fn system_color_names() -> Vec<Vec<String>> {
    vec![Vec::new(); 7]
}

/// The `get_tag_suggestions` command. No tags to suggest.
pub(crate) fn suggestions_for_command() -> Vec<TagRef> {
    Vec::new()
}
