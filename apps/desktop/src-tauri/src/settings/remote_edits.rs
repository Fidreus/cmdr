//! Settings > File systems > Servers > "Editing files on servers", read fresh from `settings.json`
//! (`FreshKeyMove::RemoteEdits`), so a change reaches the files being edited at once.
//!
//! The defaults mirror the frontend registry (`lib/settings/definitions/file-systems.ts`): the
//! store is sparse, so an untouched row reaches here as an absent key.

use std::fs;
use std::time::Duration;

/// Upload each save by itself. Boolean, on by default.
pub(super) const UPLOAD_ON_SAVE_KEY: &str = "remoteEdits.uploadOnSave";
/// The biggest original kept for undo, in megabytes (1,000,000 bytes). 0 keeps none.
pub(super) const KEEP_ORIGINALS_MB_KEY: &str = "remoteEdits.keepOriginalsUpToMb";
/// How long an original stays after editing stops, in hours.
pub(super) const KEEP_ORIGINALS_HOURS_KEY: &str = "remoteEdits.keepOriginalsForHours";

const BYTES_PER_MB: u64 = 1_000_000;
/// Past these the value isn't one the registry offers.
const MOST_MB: u64 = 2_000;
const MOST_HOURS: u64 = 24 * 30;

/// How editing servers' files behaves.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RemoteEditSettings {
    pub upload_on_save: bool,
    /// In bytes, 0 for none.
    pub keep_originals_up_to: u64,
    pub keep_originals_for: Duration,
}

impl Default for RemoteEditSettings {
    fn default() -> Self {
        Self {
            upload_on_save: true,
            keep_originals_up_to: 20 * BYTES_PER_MB,
            keep_originals_for: Duration::from_secs(4 * 3_600),
        }
    }
}

/// The settings as the file holds them now. An absent file or key reads as its default.
pub fn load_remote_edit_settings<R: tauri::Runtime>(app: &tauri::AppHandle<R>) -> RemoteEditSettings {
    let contents = crate::config::resolved_app_data_dir(app)
        .ok()
        .and_then(|dir| fs::read_to_string(dir.join("settings.json")).ok());
    parse(contents.as_deref())
}

/// The parsing half of [`load_remote_edit_settings`]. A value the registry never offers reads as the default.
fn parse(contents: Option<&str>) -> RemoteEditSettings {
    let defaults = RemoteEditSettings::default();
    let Some(json) = contents.and_then(|contents| serde_json::from_str::<serde_json::Value>(contents).ok()) else {
        return defaults;
    };
    let number = |key: &str, most: u64| json.get(key).and_then(serde_json::Value::as_u64).filter(|n| *n <= most);
    RemoteEditSettings {
        upload_on_save: json
            .get(UPLOAD_ON_SAVE_KEY)
            .and_then(serde_json::Value::as_bool)
            .unwrap_or(defaults.upload_on_save),
        keep_originals_up_to: number(KEEP_ORIGINALS_MB_KEY, MOST_MB)
            .map_or(defaults.keep_originals_up_to, |mb| mb * BYTES_PER_MB),
        keep_originals_for: number(KEEP_ORIGINALS_HOURS_KEY, MOST_HOURS)
            .map_or(defaults.keep_originals_for, |hours| Duration::from_secs(hours * 3_600)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_absent_file_key_or_a_value_nobody_offers_reads_as_the_default() {
        let defaults = RemoteEditSettings {
            upload_on_save: true,
            keep_originals_up_to: 20_000_000,
            keep_originals_for: Duration::from_secs(14_400),
        };
        for contents in [
            None,
            Some("{}"),
            Some("{not json"),
            Some(r#"{ "remoteEdits.uploadOnSave": "no", "remoteEdits.keepOriginalsUpToMb": -1 }"#),
            Some(r#"{ "remoteEdits.keepOriginalsUpToMb": 99999999, "remoteEdits.keepOriginalsForHours": 1e9 }"#),
        ] {
            assert_eq!(parse(contents), defaults, "{contents:?}");
        }
    }

    #[test]
    fn stored_values_are_read_zero_included() {
        let stored = r#"{ "remoteEdits.uploadOnSave": false, "remoteEdits.keepOriginalsUpToMb": 0, "remoteEdits.keepOriginalsForHours": 0 }"#;
        assert_eq!(
            parse(Some(stored)),
            RemoteEditSettings {
                upload_on_save: false,
                keep_originals_up_to: 0,
                keep_originals_for: Duration::ZERO,
            }
        );
    }
}
