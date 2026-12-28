//! From a file's content to exactly what an import does: everything that's here already, that the
//! organization manages, or that a registry refused is out, and the rest is both the plan and the
//! summary.

use std::collections::HashSet;
use std::hash::Hash;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use cmdr_multi_rename::presets::MultiRenamePreset;
use cmdr_network::{manual_servers, nfs_known_places, s3_known_places, sftp_known_servers, webdav_known_servers};
use cmdr_presets::{MAX_PRESETS, Preset};
use cmdr_sync::presets::SyncPreset;
use serde_json::Value;
use tauri::Runtime;
use tauri_plugin_store::Store;

use super::content::Content;
use super::servers::{self, Servers};
use super::skipped::{Skipped, shown};
use super::steps::{Favorites, PluginStoreKeys, Presets, SavedServers, Themes, has_theme, is_share_saved};
use super::transaction::{self, Step};
use super::wire::{
    CheckedFileValue, FileSetting, FileShortcut, FileValueVerdict, SetYourself, SettingsFileError,
    SettingsImportSummary, SettingsSkipReason,
};
use super::{gather, sorting};
use crate::favorites::store as favorites;
use crate::managed_policy::{ManagedPolicy, refuses_write};
use crate::state_recovery::unsaved::{SavedList, unsaved_lists};
use crate::themes::folder::{FOLDER_NAME, themes_folder};
use crate::themes::selection::{SETTING_ID as THEME, Selection};

/// How long an undo that didn't land waits before the next try.
const TAKE_BACK_AGAIN_AFTER: Duration = Duration::from_secs(10);

/// What the frontend's registries said.
pub struct Verdicts<'a> {
    pub settings: &'a [CheckedFileValue],
    pub shortcuts: &'a [CheckedFileValue],
}

fn verdict(list: &[CheckedFileValue], id: &str) -> FileValueVerdict {
    list.iter()
        .find(|checked| checked.id == id)
        .map_or(FileValueVerdict::Invalid, |checked| checked.verdict)
}

/// An import, settled. The summary the person read says the same.
#[derive(Debug)]
pub struct Plan {
    pub settings: Vec<(String, Value)>,
    pub shortcuts: Vec<(String, Value)>,
    /// The rest, with `settings`, `set_yourself`, and `shortcuts` empty.
    lists: Content,
    /// The backup's name.
    pub backup: String,
}

/// Counts what's here already, and drops it along with a second one of the same in the file.
fn keep_new<T, K: Eq + Hash>(
    entries: &mut Vec<T>,
    already_here: &mut usize,
    key: impl Fn(&T) -> K,
    is_here: impl Fn(&T) -> bool,
) {
    let mut seen = HashSet::new();
    entries.retain(|entry| {
        let is_new = !is_here(entry) && seen.insert(key(entry));
        if !is_new {
            *already_here += 1;
        }
        is_new
    });
}

fn keep_new_servers(servers: &mut Servers, already_here: &mut usize, data_dir: &Path) {
    keep_new(
        &mut servers.sftp,
        already_here,
        |server| (server.host.to_lowercase(), server.port, server.username.clone()),
        |server| sftp_known_servers::find(&server.host, server.port, &server.username).is_some(),
    );
    keep_new(
        &mut servers.webdav,
        already_here,
        |server| (server.url.clone(), server.username.clone()),
        |server| webdav_known_servers::find(&server.url, &server.username).is_some(),
    );
    keep_new(
        &mut servers.s3,
        already_here,
        |named| named.place.volume_id(),
        |named| {
            named
                .place
                .volume_id()
                .is_some_and(|id| s3_known_places::find(&id).is_some())
        },
    );
    keep_new(
        &mut servers.nfs,
        already_here,
        |named| named.place.volume_id(),
        |named| nfs_known_places::find(&named.place.volume_id()).is_some(),
    );
    let hosts = manual_servers::all(Some(data_dir));
    keep_new(&mut servers.smb_hosts, already_here, servers::SmbHost::id, |host| {
        hosts.iter().any(|entry| entry.id == host.id())
    });
    keep_new(
        &mut servers.smb_shares,
        already_here,
        |share| cmdr_network::known_shares::place_id(&share.row),
        |share| is_share_saved(&share.row),
    );
}

/// New presets by name, as many as the list has room for.
fn keep_new_presets<P: Preset>(presets: &mut Vec<P>, here: &[P], already_here: &mut usize, skipped: &mut Skipped) {
    keep_new(presets, already_here, Preset::key, |preset| {
        here.iter().any(|saved| saved.key() == preset.key())
    });
    let room = MAX_PRESETS.saturating_sub(here.len());
    for preset in presets.drain(room.min(presets.len())..) {
        skipped.add(preset.name(), SettingsSkipReason::Invalid);
    }
}

/// How many of the file's `entries` aren't in the list `here`.
fn missing(entries: &[Value], here: &[Value]) -> u32 {
    let count = entries.iter().filter(|entry| !here.contains(entry)).count();
    u32::try_from(count).unwrap_or(u32::MAX)
}

/// Settles what an import of `content` does, and the summary that says so.
pub fn settle(
    mut content: Content,
    mut skipped: Skipped,
    verdicts: &Verdicts<'_>,
    policy: &ManagedPolicy,
    data_dir: &Path,
    token: &str,
) -> (Plan, SettingsImportSummary) {
    let mut already_here = 0;

    let folder = themes_folder(data_dir);
    keep_new(
        &mut content.themes,
        &mut already_here,
        |theme| theme.file.to_lowercase(),
        |theme| has_theme(&folder, &theme.file),
    );
    keep_new(
        &mut content.favorites,
        &mut already_here,
        |favorite| favorite.path.trim_end_matches('/').to_string(),
        favorites::is_saved,
    );
    keep_new_servers(&mut content.servers, &mut already_here, data_dir);
    keep_new_presets(
        &mut content.multi_rename_presets,
        &crate::multi_rename::preset_store::PRESETS.entries(),
        &mut already_here,
        &mut skipped,
    );
    keep_new_presets(
        &mut content.sync_presets,
        &crate::sync::preset_store::PRESETS.entries(),
        &mut already_here,
        &mut skipped,
    );
    let letters = favorites::free_letters(&content.favorites, &content.letters);
    content.letters = letters;

    let has_its_theme = |value: &Value| match value.as_str().map(Selection::parse) {
        Some(Selection::File(name)) => {
            has_theme(&folder, &name)
                || content
                    .themes
                    .iter()
                    .any(|theme| theme.file.eq_ignore_ascii_case(&name))
        }
        _ => true,
    };
    let mut settings = Vec::new();
    for (id, value) in std::mem::take(&mut content.settings) {
        match verdict(verdicts.settings, &id) {
            _ if refuses_write(policy, &id, &value) => skipped.add(&id, SettingsSkipReason::Managed),
            FileValueVerdict::Same => {}
            FileValueVerdict::Changes if id != THEME || has_its_theme(&value) => settings.push((id, value)),
            FileValueVerdict::Changes | FileValueVerdict::Invalid => skipped.add(&id, SettingsSkipReason::Invalid),
        }
    }
    let mut set_yourself = Vec::new();
    for (id, value) in std::mem::take(&mut content.set_yourself) {
        match verdict(verdicts.settings, &id) {
            _ if refuses_write(policy, &id, &value) => skipped.add(&id, SettingsSkipReason::Managed),
            FileValueVerdict::Same => {}
            FileValueVerdict::Changes => {
                let shown = FileSetting::new(&id, &shown_value(&value));
                set_yourself.extend(shown.map(|FileSetting { id, value }| SetYourself::Setting { id, value }));
            }
            FileValueVerdict::Invalid => skipped.add(&id, SettingsSkipReason::Invalid),
        }
    }
    let mut shortcuts = Vec::new();
    for (id, keys) in std::mem::take(&mut content.shortcuts) {
        match verdict(verdicts.shortcuts, &id) {
            FileValueVerdict::Same => {}
            FileValueVerdict::Changes => shortcuts.push((id, Value::from(keys))),
            FileValueVerdict::Invalid => skipped.add(&id, SettingsSkipReason::Invalid),
        }
    }

    let count = missing(&content.open_rules, &gather::open_rules());
    if count > 0 {
        set_yourself.push(SetYourself::OpenRules { count });
    }
    let count = missing(&content.send_to_apps, &gather::send_to_apps());
    if count > 0 {
        set_yourself.push(SetYourself::SendToApps { count });
    }
    let servers = server_labels(&content.servers);
    for server in &content.servers.with_key_file {
        if servers.contains(server) {
            set_yourself.push(SetYourself::KeyFile { server: server.clone() });
        }
    }

    let backup = transaction::new_backup_name(data_dir);
    let summary = SettingsImportSummary {
        token: token.to_string(),
        settings: settings
            .iter()
            .filter_map(|(id, value)| FileSetting::new(id, &shown_value(value)))
            .collect(),
        shortcuts: shortcuts
            .iter()
            .map(|(id, keys)| FileShortcut {
                command_id: id.clone(),
                keys: (keys.as_array().into_iter().flatten())
                    .filter_map(|key| Some(shown(key.as_str()?)))
                    .collect(),
            })
            .collect(),
        favorites: (content.favorites.iter())
            .map(|favorite| servers::label(&favorite.name, &favorite.path))
            .collect(),
        letters: u32::try_from(content.letters.len()).unwrap_or(u32::MAX),
        servers,
        presets: (content.multi_rename_presets.iter().map(|preset| &preset.name))
            .chain(content.sync_presets.iter().map(|preset| &preset.name))
            .map(|name| shown(name))
            .collect(),
        themes: content.themes.iter().map(|theme| shown(&theme.file)).collect(),
        already_here: u32::try_from(already_here).unwrap_or(u32::MAX),
        set_yourself,
        skipped: skipped.items,
        more_skipped: skipped.more,
        backup_folder: transaction::backup_folder(data_dir, &backup)
            .to_string_lossy()
            .into_owned(),
    };
    let plan = Plan {
        settings,
        shortcuts,
        lists: content,
        backup,
    };
    (plan, summary)
}

/// `value` with its text fit to show.
fn shown_value(value: &Value) -> Value {
    match value {
        Value::String(text) => Value::String(shown(text)),
        Value::Array(list) => list.iter().map(shown_value).collect(),
        plain => plain.clone(),
    }
}

fn server_labels(add: &Servers) -> Vec<String> {
    let sftp = add.sftp.iter().map(servers::sftp_label);
    let webdav = add.webdav.iter().map(servers::webdav_label);
    let s3 = add.s3.iter().map(servers::s3_label);
    let nfs = add.nfs.iter().map(servers::nfs_label);
    let hosts = add.smb_hosts.iter().map(servers::smb_host_label);
    let shares = add.smb_shares.iter().map(servers::smb_share_label);
    sftp.chain(webdav)
        .chain(s3)
        .chain(nfs)
        .chain(hosts)
        .chain(shares)
        .collect()
}

/// The windows' two stores, and the data folder the rest live in.
pub struct Live<R: Runtime> {
    pub settings: Arc<Store<R>>,
    pub shortcuts: Arc<Store<R>>,
    pub data_dir: PathBuf,
}

/// Why the shared copy couldn't go to disk before the backup: no room (or no way to write there), which
/// a restart doesn't help, or a store that didn't load, which it can.
fn unsaved(e: &tauri_plugin_store::Error) -> SettingsFileError {
    match e {
        tauri_plugin_store::Error::Io(e) => {
            log::warn!(target: "settings_file", "couldn't save the settings before an import: {:?}", e.kind());
            SettingsFileError::NoBackup
        }
        _ => SettingsFileError::NotReady,
    }
}

impl Plan {
    /// Does it, and answers itself back for whoever hears about it.
    pub fn apply<R: Runtime>(mut self, live: Live<R>) -> Result<Self, SettingsFileError> {
        // The one thing outside the file that could say no since the summary.
        let policy = crate::managed_policy::current();
        if self
            .settings
            .iter()
            .any(|(id, value)| refuses_write(&policy, id, value))
        {
            return Err(SettingsFileError::Changed);
        }
        if !unsaved_lists().is_empty() {
            return Err(SettingsFileError::NotReady);
        }
        // The backup copies files, so what only the windows' shared copy holds goes to disk first.
        // One whose file didn't load refuses here, and nothing gets written over it.
        live.settings
            .save()
            .and_then(|()| live.shortcuts.save())
            .map_err(|e| unsaved(&e))?;
        let data_dir = live.data_dir.clone();
        let files = self.files();
        let mut steps = self.steps(live);
        let outcome = transaction::run(&data_dir, &self.backup, &files, &mut steps);
        if outcome == Err(SettingsFileError::NotUndone) {
            std::thread::spawn(move || {
                transaction::keep_taking_back(&data_dir, &mut steps, || std::thread::sleep(TAKE_BACK_AGAIN_AFTER));
            });
        }
        outcome.map(|()| self)
    }

    /// Every file it may write, relative to the data folder.
    fn files(&self) -> Vec<String> {
        let themes = self
            .lists
            .themes
            .iter()
            .map(|theme| format!("{FOLDER_NAME}/{}", theme.file));
        sorting::travelling_files().into_iter().chain(themes).collect()
    }

    /// One step per store. Settings last: they name themes, and they're what the backend reacts to as
    /// they land. Takes the lists along, so `settings` and `shortcuts` are all that's left in `self`.
    fn steps<R: Runtime>(&mut self, live: Live<R>) -> Vec<Box<dyn Step + Send>> {
        let lists = std::mem::take(&mut self.lists);
        let shortcut_keys = self
            .shortcuts
            .iter()
            .map(|(id, keys)| (format!("{}{id}", gather::SHORTCUT_PREFIX), keys.clone()))
            .collect();
        let renames = live.data_dir.join(crate::multi_rename::preset_store::FILENAME);
        let syncs = live.data_dir.join(crate::sync::preset_store::FILENAME);
        vec![
            Box::new(Themes {
                folder: themes_folder(&live.data_dir),
                add: lists.themes,
                written: Vec::new(),
            }),
            Box::new(SavedServers {
                add: lists.servers,
                data_dir: Some(live.data_dir),
                undo: Vec::new(),
            }),
            Box::new(Favorites {
                add: lists.favorites,
                letters: lists.letters,
                added: favorites::Imported::default(),
            }),
            Box::new(Presets {
                add: lists.multi_rename_presets,
                list: move |change: &mut dyn FnMut(&mut Vec<MultiRenamePreset>) -> bool| {
                    crate::multi_rename::preset_store::PRESETS.edit_at(Some(&renames), "an import", change);
                },
                saved: SavedList::MultiRenamePresets,
                added: Vec::new(),
            }),
            Box::new(Presets {
                add: lists.sync_presets,
                list: move |change: &mut dyn FnMut(&mut Vec<SyncPreset>) -> bool| {
                    crate::sync::preset_store::PRESETS.edit_at(Some(&syncs), "an import", change);
                },
                saved: SavedList::SyncPresets,
                added: Vec::new(),
            }),
            Box::new(PluginStoreKeys::new(live.shortcuts, shortcut_keys)),
            Box::new(PluginStoreKeys::new(live.settings, self.settings.clone())),
        ]
    }
}

#[cfg(test)]
#[path = "plan_tests.rs"]
mod tests;
