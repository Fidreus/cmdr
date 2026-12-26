//! The app's answer to the agent tools' `IndexReads` seam: the drive index (`index_host::index`),
//! read by volume id, one call per method. The index owns the rules (a volume the host doesn't
//! serve answers from the database its last walk left); this only hands its answers across.

use crate::from_app::from_app;
use cmdr_agent_tools::{IndexReads, IndexVolumeFact};
use cmdr_fs::volume::VolumeId;
use cmdr_index::store::{DirStats, EntryRow};

/// The app's drive index.
pub struct AppIndexReads;

impl IndexReads for AppIndexReads {
    fn list_children(&self, volume_id: &VolumeId, path: &str) -> Result<Option<Vec<EntryRow>>, String> {
        (from_app().engines.index)()
            .list_children(volume_id, path)
            .map_err(|e| e.to_string())
    }

    fn entry(&self, volume_id: &VolumeId, path: &str) -> Result<Option<EntryRow>, String> {
        (from_app().engines.index)()
            .entry(volume_id, path)
            .map_err(|e| e.to_string())
    }

    fn dir_stats(&self, volume_id: &VolumeId, path: &str) -> Result<Option<DirStats>, String> {
        (from_app().engines.index)()
            .dir_stats(volume_id, path)
            .map_err(|e| e.to_string())
    }

    fn dir_stats_batch(&self, volume_id: &VolumeId, paths: &[String]) -> Result<Vec<Option<DirStats>>, String> {
        (from_app().engines.index)()
            .dir_stats_batch(volume_id, paths)
            .map_err(|e| e.to_string())
    }

    fn volume_status(&self, volume_id: &VolumeId) -> IndexVolumeFact {
        let status = (from_app().engines.index)().volume_status(volume_id);
        IndexVolumeFact {
            enabled: status.enabled,
            freshness: status.freshness,
            signals_lost: status.coalesced_signals_since_sweep > 0,
            rescans_due: status.rescans_due,
        }
    }

    fn walked_roots(&self, volume_id: &VolumeId) -> Vec<String> {
        (from_app().engines.index)()
            .status(volume_id)
            .map(|s| s.walked_roots)
            .unwrap_or_default()
    }

    fn scan_skips(&self, volume_id: &VolumeId, path: &str) -> bool {
        (from_app().engines.index)().scan_skips(volume_id, path)
    }
}
