//! What an export takes out of each live store. The stores are asked, not their files, so a change
//! made a moment ago is in it.

use serde_json::{Map, Value};
use tauri::{AppHandle, Runtime};

use cmdr_network::{
    known_shares, manual_servers, nfs_known_places, s3_known_places, sftp_known_servers, webdav_known_servers,
};

use super::content::{self, Sections, Theme};
use super::servers;
use super::steps::plugin_store;
use super::wire::SettingsFileError;
use crate::favorites::store as favorites;

/// A key of `shortcuts.json` starts with this, then the command's id.
pub const SHORTCUT_PREFIX: &str = "shortcut:";
/// How much of the file themes may fill, as the JSON they become there. The rest of a real one is a few kB.
const MAX_THEME_BYTES: usize = 1_000_000;

/// Everything that goes in, and the themes that didn't.
pub fn sections<R: Runtime>(app: &AppHandle<R>) -> Result<(Sections, Vec<String>), SettingsFileError> {
    let stored = |file| plugin_store(app, file).map(|store| store.entries());
    let (Some(settings), Some(shortcuts)) = (stored("settings.json"), stored("shortcuts.json")) else {
        return Err(SettingsFileError::NotReady);
    };
    let (themes, themes_left_out) = themes(&crate::config::resolved_app_data_dir(app).unwrap_or_default());
    let sections = Sections {
        settings: sorted(
            settings
                .iter()
                .filter_map(|(id, value)| Some((id.clone(), content::setting_out(id, value)?))),
        ),
        shortcuts: sorted(
            shortcuts
                .into_iter()
                .filter_map(|(key, keys)| Some((key.strip_prefix(SHORTCUT_PREFIX)?.to_string(), keys)))
                .filter(|(_, keys)| keys.is_array()),
        ),
        favorites: favorites::list().iter().map(content::favorite_out).collect(),
        letters: location_letters()
            .into_iter()
            .map(|(id, letter)| (id, Value::String(letter)))
            .collect(),
        servers: saved_servers(),
        open_rules: open_rules(),
        send_to_apps: send_to_apps(),
        multi_rename_presets: crate::multi_rename::preset_store::PRESETS
            .entries()
            .iter()
            .map(content::multi_rename_preset_out)
            .collect(),
        sync_presets: crate::sync::preset_store::PRESETS
            .entries()
            .iter()
            .map(content::sync_preset_out)
            .collect(),
        themes,
    };
    Ok((sections, themes_left_out))
}

/// In key order, so two exports of the same settings are the same text.
fn sorted(entries: impl Iterator<Item = (String, Value)>) -> Map<String, Value> {
    let mut entries: Vec<(String, Value)> = entries.collect();
    entries.sort_by(|a, b| a.0.cmp(&b.0));
    entries.into_iter().collect()
}

/// The picker letters of rows that aren't favorites, by volume id.
pub fn location_letters() -> Vec<(String, String)> {
    favorites::row_shortcuts()
        .into_iter()
        .filter(|(id, _)| !id.as_str().starts_with(crate::favorites::FAVORITE_ROW_PREFIX))
        .map(|(id, letter)| (id.to_string(), letter))
        .collect()
}

pub fn open_rules() -> Vec<Value> {
    cmdr_file_tools::open_rules::OPEN_RULES
        .rules()
        .iter()
        .map(content::open_rule_out)
        .collect()
}

/// The apps alone: when each was last used is history.
pub fn send_to_apps() -> Vec<Value> {
    let (_, apps) = cmdr_file_tools::send_to::SEND_TO.snapshot();
    apps.iter().map(|entry| content::app_out(&entry.app)).collect()
}

fn saved_servers() -> Map<String, Value> {
    let data_dir = crate::network_host::network().data_dir.as_deref();
    let shares = known_shares::saved_shares();
    let share_out = |share: &known_shares::KnownNetworkShare| {
        let direct = known_shares::direct_connection_enabled(&[&share.server_name], &share.share_name);
        servers::smb_share_out(share, direct)
    };
    let list = |entries: Vec<Option<Value>>| Value::Array(entries.into_iter().flatten().collect());
    [
        (
            "sftp",
            list(sftp_known_servers::all().iter().map(servers::sftp_out).collect()),
        ),
        (
            "webdav",
            list(webdav_known_servers::all().iter().map(servers::webdav_out).collect()),
        ),
        ("s3", list(s3_known_places::all().iter().map(servers::s3_out).collect())),
        (
            "nfs",
            list(nfs_known_places::all().iter().map(servers::nfs_out).collect()),
        ),
        (
            "smbServers",
            list(
                manual_servers::all(data_dir)
                    .iter()
                    .map(servers::smb_host_out)
                    .collect(),
            ),
        ),
        ("smbShares", list(shares.iter().map(share_out).collect())),
    ]
    .into_iter()
    .map(|(section, entries)| (section.to_string(), entries))
    .collect()
}

/// What `text` takes as JSON, its quotes and escapes included.
fn json_len(text: &str) -> usize {
    Value::from(text).to_string().len()
}

/// The theme files in the data folder, by name, and the names of the ones that didn't read or fit.
fn themes(data_dir: &std::path::Path) -> (Vec<Theme>, Vec<String>) {
    use crate::themes::{folder, read, selection};
    let folder = folder::themes_folder(data_dir);
    let mut names: Vec<String> = cmdr_fs::dir_read::read_dir(&folder)
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|entry| entry.file_name().into_string().ok())
        .filter(|name| selection::is_bare_theme_file_name(name) && !name.starts_with('.'))
        .collect();
    names.sort_unstable();
    let (mut themes, mut left_out, mut bytes) = (Vec::new(), Vec::new(), 0);
    for file in names {
        match folder::locate(&folder, &file).map(|path| read::read_source(&path)) {
            Ok(Ok(text)) if bytes + json_len(&text) <= MAX_THEME_BYTES => {
                bytes += json_len(&text);
                themes.push(Theme { file, text });
            }
            _ => left_out.push(file),
        }
    }
    (themes, left_out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::TestDir;

    /// An import refuses a file past its limit, so an export mustn't write one: quotes and line breaks
    /// take more room in JSON than in the theme file.
    #[test]
    fn themes_fill_no_more_than_their_share_once_theyre_json() {
        let dir = TestDir::new("settings_file_themes");
        let folder = crate::themes::folder::themes_folder(&dir);
        std::fs::create_dir_all(&folder).expect("create");
        let each = crate::themes::read::MAX_BYTES as usize;
        let count = MAX_THEME_BYTES / each + 1;
        for n in 0..count {
            std::fs::write(folder.join(format!("t{n:03}.toml")), "\"".repeat(each)).expect("write");
        }
        let (themes, left_out) = themes(&dir);
        assert_eq!(themes.len() + left_out.len(), count);
        let written: usize = themes.iter().map(|theme| json_len(&theme.text)).sum();
        assert!(
            !themes.is_empty() && written <= MAX_THEME_BYTES,
            "too much JSON: {written}"
        );
    }
}
