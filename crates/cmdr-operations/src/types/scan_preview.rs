//! A scan preview's vocabulary: which dialog it walks for, and how a start answers.

use cmdr_fs::volume::VolumeId;
use serde::{Deserialize, Serialize};

use super::HomeFolderRelation;

/// Which dialog a scan preview walks for, which decides what the walk keeps
/// beyond its totals.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub enum ScanPreviewPurpose {
    /// A copy or a move: the walk also builds the transfer's live tree
    /// (`transfer_tree/`), so the operation that consumes the preview has it
    /// from its first moment.
    Transfer,
    /// A compress: the local walk samples a compressed-size estimate. The tree
    /// comes from the compress plan instead.
    Compress,
    /// A delete or a trash: totals only. ❌ Never a tree, which only transfers
    /// show.
    Delete,
}

/// Result of starting a scan preview.
#[derive(Debug, Clone, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
#[allow(
    missing_docs,
    reason = "a wire type: every `///` here reaches `bindings.ts` as JSDoc, so its fields and variants stay as they ship"
)]
pub struct ScanPreviewStartResult {
    pub preview_id: String,
}

/// Why a scan preview wouldn't start. Nothing is walked and no preview exists.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(tag = "type", rename_all = "snake_case", rename_all_fields = "camelCase")]
#[allow(
    missing_docs,
    reason = "a wire type: every `///` here reaches `bindings.ts` as JSDoc, so its fields and variants stay as they ship"
)]
pub enum ScanPreviewRefusal {
    /// No volume answers for the source's (non-local) volume id: a phone that was
    /// unplugged, or one listed but not connected, typically under a
    /// search-results pane still showing its files. Walking the path on the Mac
    /// instead is what this exists to stop: it can only fail, and the dialog
    /// would then offer a Retry that never works.
    SourceNotConnected {
        #[serde(with = "cmdr_fs::volume::stored_volume_id")]
        #[specta(type = String)]
        volume_id: VolumeId,
    },
    /// A delete or trash preview over the person's own home folder, or a folder
    /// holding it. The delete itself would refuse the same way
    /// (`WriteOperationError::HomeFolder`), so the dialog shows why and offers no
    /// Delete button, and nothing sizes up the whole disk first.
    HomeFolder { path: String, relation: HomeFolderRelation },
}

/// A settled scan preview's cached totals, as `Operations::get_scan_preview_totals`
/// reads them back: what a test asserts the walk cached. Never on the wire: the
/// dialogs mint their preview id before the start, so they read the complete
/// event and need no recovery read.
#[cfg(any(test, feature = "testing"))]
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ScanPreviewTotals {
    /// Files the walk counted.
    pub files_total: usize,
    /// Folders the walk counted.
    pub dirs_total: usize,
    /// Write footprint (un-dedup'd).
    pub bytes_total: u64,
    /// `du`-equivalent source footprint (hardlinks counted once). See
    /// `ScanPreviewCompleteEvent::dedup_bytes_total`.
    pub dedup_bytes_total: u64,
}
