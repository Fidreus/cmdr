//! What a rename would reach, for its dialog before anything is written: the same finding
//! walk the operation runs (`walk.rs`), with no progress and no write, stopped by the dialog.

use cmdr_fs::volume::VolumeId;
use std::sync::Arc;
use std::time::Duration;

use cmdr_fs::finder_tags::TagRename;
use tokio_util::sync::CancellationToken;

use super::TagRenameReach;
use super::walk::Walker;

/// How many items a rename would touch, and how many already carry the new name.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TagRenameCount {
    /// Items within the reach carrying the old name (in any spelling).
    pub carrying: usize,
    /// Items within the reach already carrying the new name: more than zero means the rename
    /// merges two tags. Always zero for a respell.
    pub carrying_target: usize,
    /// The new name's color on the first of those items, `None` when none carries it.
    pub target_color: Option<u8>,
}

impl crate::Operations {
    /// Counts what `rename` would reach within `reach` on `volume_id`, reading without writing.
    /// A `cancel` (the dialog closed, or the person picked another scope) stops it between
    /// folders and answers `None`, as does a volume that isn't registered or stores no tags,
    /// and one that left mid-walk.
    pub async fn tag_rename_count(
        &self,
        volume_id: &VolumeId,
        rename: &TagRename,
        reach: &TagRenameReach,
        cancel: &CancellationToken,
    ) -> Option<TagRenameCount> {
        let volume = self.host().volumes().get(volume_id)?;
        if !volume.supports_xattrs() {
            return None;
        }
        let state = Arc::new(self.new_operation_state(Duration::ZERO));
        let mut walker = Walker::new(&volume, volume_id, None, &state, rename, Some(cancel.clone()));
        let tagged = walker.find(reach).await.ok()?;
        Some(TagRenameCount {
            carrying: tagged.len(),
            carrying_target: walker.carrying_target,
            target_color: walker.target_color,
        })
    }
}
