//! The dialog's last settings: one entry that survives a restart, read back as saved.

use cmdr_sync::model::{CompareBy, CompareOptions, NameFilter, SyncMode};
use cmdr_sync::view::SyncShowFilters;

use super::last_settings::{LastSync, SyncLastSettings};
use crate::recents::RecentsFile;

fn settings(mode: SyncMode, include: &str) -> SyncLastSettings {
    SyncLastSettings {
        mode,
        options: CompareOptions {
            by: CompareBy::SizeOnly,
            ignore_hour_shift: true,
            time_offset_secs: 3600,
            subfolders: false,
            include_hidden: true,
            filter: NameFilter {
                include: vec![include.to_string()],
                exclude: vec!["*.tmp".to_string()],
            },
            ..CompareOptions::default()
        },
        filters: SyncShowFilters {
            equal: false,
            singles: false,
            ..SyncShowFilters::default()
        },
    }
}

#[test]
fn the_last_settings_keep_one_entry_and_survive_a_restart() {
    let dir = tempfile::tempdir().expect("tempdir");
    let path = dir.path().join("sync-last.json");

    let writer: RecentsFile<LastSync> = RecentsFile::new();
    writer.add_at(Some(&path), LastSync::new(settings(SyncMode::BothWays, "*.jpg")), 1);
    writer.add_at(Some(&path), LastSync::new(settings(SyncMode::MirrorRight, "*.png")), 1);

    let reader: RecentsFile<LastSync> = RecentsFile::new();
    reader.load_at(&path);
    let entries = reader.entries(None);
    assert_eq!(entries.len(), 1, "saving replaces the one entry");
    assert_eq!(entries[0].settings, settings(SyncMode::MirrorRight, "*.png"));
}

/// A file from a build that didn't keep the show filters (or any option) reads with
/// those at their defaults: everything shows.
#[test]
fn a_missing_field_reads_as_its_default() {
    let last: LastSync = serde_json::from_value(serde_json::json!({
        "id": "last",
        "mode": "updateRight",
        "options": { "subfolders": false },
    }))
    .expect("reads");
    assert_eq!(last.settings.mode, SyncMode::UpdateRight);
    assert!(!last.settings.options.subfolders);
    assert_eq!(last.settings.options.by, CompareOptions::default().by);
    assert_eq!(last.settings.filters, SyncShowFilters::default());
}
