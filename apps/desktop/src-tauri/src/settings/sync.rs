//! The Synchronize folders settings a review and a run read fresh from `settings.json`
//! (`sync.noTrashTarget`, `sync.maxRemovalPercent`), so a change applies to the next
//! confirmation with no restart and no applier push. Both keys are `ReadAtUse` in
//! `store_watch::fresh_key_move`, so the file holds a change before the next read.
//!
//! The defaults mirror the frontend registry (`lib/settings/definitions/advanced.ts`):
//! the store is sparse, so an untouched row reaches here as an absent key.

use std::fs;

use cmdr_sync::guards::DEFAULT_MAX_REMOVAL_PERCENT;

/// What a run does with a delete on a side that has no trash (`sync.noTrashTarget`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NoTrashTarget {
    /// Delete for good. The default: the confirmation shows these as their own group.
    DeletePermanently,
    /// Move into `.cmdr-sync/deleted/<date time>/` on that side instead.
    KeepInDatedFolder,
}

/// The settings a sync's review and run read.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SyncSettings {
    /// `sync.noTrashTarget`.
    pub no_trash_target: NoTrashTarget,
    /// `sync.maxRemovalPercent`, 1 to 100; 100 turns the check off.
    pub max_removal_percent: u8,
}

impl Default for SyncSettings {
    fn default() -> Self {
        Self {
            no_trash_target: NoTrashTarget::DeletePermanently,
            max_removal_percent: DEFAULT_MAX_REMOVAL_PERCENT,
        }
    }
}

/// The sync settings, read fresh from `settings.json`. An absent file or key reads as
/// its default.
pub fn load_sync_settings<R: tauri::Runtime>(app: &tauri::AppHandle<R>) -> SyncSettings {
    let contents = crate::config::resolved_app_data_dir(app)
        .ok()
        .and_then(|dir| fs::read_to_string(dir.join("settings.json")).ok());
    parse_sync_settings(contents.as_deref())
}

/// The parsing half of [`load_sync_settings`], pure so it's tested without an app
/// handle. A value that isn't one the registry offers reads as the default: the
/// limit's default is the safer side to fall on, and so is deleting for good over
/// filling a share with set-aside copies nobody asked for.
pub(super) fn parse_sync_settings(contents: Option<&str>) -> SyncSettings {
    let json = contents.and_then(|contents| serde_json::from_str::<serde_json::Value>(contents).ok());
    let defaults = SyncSettings::default();
    let Some(json) = json else {
        return defaults;
    };
    let no_trash_target = match json.get("sync.noTrashTarget").and_then(|v| v.as_str()) {
        Some("keepInDatedFolder") => NoTrashTarget::KeepInDatedFolder,
        _ => NoTrashTarget::DeletePermanently,
    };
    let max_removal_percent = json
        .get("sync.maxRemovalPercent")
        .and_then(serde_json::Value::as_u64)
        .filter(|percent| (1..=100).contains(percent))
        .and_then(|percent| u8::try_from(percent).ok())
        .unwrap_or(defaults.max_removal_percent);
    SyncSettings {
        no_trash_target,
        max_removal_percent,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_absent_file_or_key_reads_as_the_defaults() {
        let defaults = SyncSettings {
            no_trash_target: NoTrashTarget::DeletePermanently,
            max_removal_percent: 50,
        };
        assert_eq!(parse_sync_settings(None), defaults);
        assert_eq!(parse_sync_settings(Some("{}")), defaults);
        assert_eq!(parse_sync_settings(Some("{not json")), defaults);
    }

    #[test]
    fn the_stored_values_are_read() {
        let stored = r#"{ "sync.noTrashTarget": "keepInDatedFolder", "sync.maxRemovalPercent": 80 }"#;
        assert_eq!(
            parse_sync_settings(Some(stored)),
            SyncSettings {
                no_trash_target: NoTrashTarget::KeepInDatedFolder,
                max_removal_percent: 80,
            }
        );
    }

    #[test]
    fn a_value_the_registry_never_offers_reads_as_the_default() {
        for stored in [
            r#"{ "sync.maxRemovalPercent": 0 }"#,
            r#"{ "sync.maxRemovalPercent": 101 }"#,
            r#"{ "sync.maxRemovalPercent": "60" }"#,
            r#"{ "sync.maxRemovalPercent": -5 }"#,
        ] {
            assert_eq!(parse_sync_settings(Some(stored)).max_removal_percent, 50, "{stored}");
        }
        assert_eq!(
            parse_sync_settings(Some(r#"{ "sync.noTrashTarget": "shred" }"#)).no_trash_target,
            NoTrashTarget::DeletePermanently
        );
    }
}
