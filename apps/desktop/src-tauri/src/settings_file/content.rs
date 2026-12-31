//! A settings file's content: its shape on the way out ([`write()`]), and what an import makes of one
//! ([`Content::read`]), with everything it won't take named.

use std::collections::BTreeMap;

use cmdr_file_tools::open_rules::{OpenRule, RuleApp};
use cmdr_fs::app_path::AppPathBuf;
use cmdr_fs::tilde;
use cmdr_fs::volume::app_paths::path_under;
use cmdr_fs::volume::{FavoriteVolume, VolumeId};
use cmdr_multi_rename::presets::MultiRenamePreset;
use cmdr_sync::presets::{SyncLocation, SyncPreset};
use serde_json::{Map, Value, json};

use super::address;
use super::servers::Servers;
use super::skipped::{Fields, MAX_ENTRIES, MAX_TEXT, Skipped, is_plain_text, typed};
use super::sorting::{self, Sort};
use super::wire::{SettingsFileError, SettingsSkipReason};
use crate::favorites::store::Favorite;
use crate::themes::selection::{Selection, is_bare_theme_file_name};

/// What `format` says in every settings file.
const FORMAT: &str = "cmdr-settings";
/// The format's version. Raise it only for a change an older Cmdr would misread: one it can skip and
/// name needs no new version.
const FORMAT_VERSION: u64 = 1;

/// The setting whose value holds one record per AI provider.
const AI_PROVIDER_SETUPS: &str = "ai.cloudProviderConfigs";

/// The keys that go to the latest download from any app, spelled as this OS spells them.
const SYSTEM_WIDE_KEYS: &str = "behavior.fileSystemWatching.globalGoToLatestShortcut.binding";

/// Everything an import can take, checked. What it can't is in the [`Skipped`] beside it.
#[derive(Debug, Default)]
pub struct Content {
    /// Settings an import may apply, once the registry agrees with the value.
    pub settings: Vec<(String, Value)>,
    /// Settings it only names.
    pub set_yourself: Vec<(String, Value)>,
    pub shortcuts: Vec<(String, Vec<String>)>,
    pub favorites: Vec<Favorite>,
    pub letters: BTreeMap<VolumeId, String>,
    pub servers: Servers,
    pub open_rules: Vec<Value>,
    pub send_to_apps: Vec<Value>,
    pub multi_rename_presets: Vec<MultiRenamePreset>,
    pub sync_presets: Vec<SyncPreset>,
    pub themes: Vec<Theme>,
}

/// A theme file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Theme {
    /// A bare `*.toml` name.
    pub file: String,
    pub text: String,
}

/// The sections of a file on its way out, each as it goes in.
#[derive(Debug, Default)]
pub struct Sections {
    pub settings: Map<String, Value>,
    pub shortcuts: Map<String, Value>,
    pub favorites: Vec<Value>,
    pub letters: Map<String, Value>,
    pub servers: Map<String, Value>,
    pub open_rules: Vec<Value>,
    pub send_to_apps: Vec<Value>,
    pub multi_rename_presets: Vec<Value>,
    pub sync_presets: Vec<Value>,
    pub themes: Vec<Theme>,
}

/// The file's text: readable JSON, its own description first.
pub fn write(sections: &Sections, app_version: &str, saved_at: &str) -> Result<String, serde_json::Error> {
    let themes: Vec<Value> = sections
        .themes
        .iter()
        .map(|theme| json!({ "file": theme.file, "text": theme.text }))
        .collect();
    let mut text = serde_json::to_string_pretty(&json!({
        "format": FORMAT,
        "formatVersion": FORMAT_VERSION,
        "appVersion": app_version,
        "system": std::env::consts::OS,
        "savedAt": saved_at,
        "settings": sections.settings,
        "shortcuts": sections.shortcuts,
        "favorites": sections.favorites,
        "locationLetters": sections.letters,
        "servers": sections.servers,
        "openRules": sections.open_rules,
        "sendToApps": sections.send_to_apps,
        "multiRenamePresets": sections.multi_rename_presets,
        "syncPresets": sections.sync_presets,
        "themes": themes,
    }))?;
    text.push('\n');
    Ok(text)
}

/// The stored setting `id` as the file carries it, or `None` when it stays here.
pub fn setting_out(id: &str, value: &Value) -> Option<Value> {
    if !matches!(sorting::setting(id)?, Sort::Travels | Sort::SetYourself) {
        return None;
    }
    match value {
        Value::String(text) if id == AI_PROVIDER_SETUPS => Some(Value::String(ai_setups_out(text)?)),
        value => Some(without_passwords(value)),
    }
}

fn without_passwords(value: &Value) -> Value {
    match value {
        Value::String(text) if text.contains("://") => Value::String(address::name(text)),
        Value::Array(list) => list.iter().map(without_passwords).collect(),
        value => value.clone(),
    }
}

/// Each provider's model and address, the address without anything secret. Rebuilt field by field:
/// whatever else a record holds stays here.
fn ai_setups_out(text: &str) -> Option<String> {
    let Value::Object(setups) = serde_json::from_str(text).ok()? else {
        return None;
    };
    let kept: Map<String, Value> = setups
        .into_iter()
        .map(|(provider, setup)| {
            let mut fields = Map::new();
            if let Some(model) = setup.get("model").and_then(Value::as_str) {
                fields.insert("model".to_string(), model.into());
            }
            if let Some(url) = setup
                .get("baseUrl")
                .and_then(Value::as_str)
                .and_then(address::web_address)
            {
                fields.insert("baseUrl".to_string(), url.into());
            }
            (provider, Value::Object(fields))
        })
        .collect();
    serde_json::to_string(&kept).ok()
}

pub fn favorite_out(favorite: &Favorite) -> Value {
    let Favorite {
        id: _,
        path,
        name,
        shortcut,
        volume,
    } = favorite;
    let volume = volume.as_ref().map(|volume| {
        let FavoriteVolume { id, root, name } = volume;
        json!({ "id": id.as_str(), "root": address::path(root), "name": address::name(name) })
    });
    json!({
        "name": address::name(name),
        "path": home_out(&address::path(path), tilde::home_folder().as_deref()),
        "letter": shortcut,
        "volume": volume,
    })
}

/// A place in the home folder as `~/…`: the account often has another name on the other computer,
/// and the file needn't tell what it's called here.
fn home_out(path: &str, home: Option<&str>) -> String {
    match home.filter(|home| *home != "/").and_then(|home| path_under(path, home)) {
        Some("") => "~".to_string(),
        Some(rest) => format!("~/{rest}"),
        None => path.to_string(),
    }
}

pub fn open_rule_out(rule: &OpenRule) -> Value {
    let OpenRule {
        extensions,
        open,
        view,
        edit,
    } = rule;
    json!({
        "extensions": extensions,
        "open": open.as_ref().map(app_out),
        "view": view.as_ref().map(app_out),
        "edit": edit.as_ref().map(app_out),
    })
}

pub fn app_out(app: &RuleApp) -> Value {
    let RuleApp {
        bundle_id,
        path,
        display_name,
    } = app;
    json!({ "bundleId": bundle_id, "path": path.to_string_lossy(), "name": display_name })
}

pub fn multi_rename_preset_out(preset: &MultiRenamePreset) -> Value {
    let MultiRenamePreset { id: _, name, spec } = preset;
    json!({ "name": name, "spec": spec })
}

pub fn sync_preset_out(preset: &SyncPreset) -> Value {
    let SyncPreset {
        id: _,
        name,
        left,
        right,
        mode,
        options,
    } = preset;
    let side = |side: &Option<SyncLocation>| {
        side.as_ref().map(|location| {
            let SyncLocation { volume_id, path } = location;
            json!({ "volumeId": volume_id.as_str(), "path": address::path(path) })
        })
    };
    json!({ "name": name, "left": side(left), "right": side(right), "mode": mode, "options": options })
}

impl Content {
    /// Reads a parsed file. Refuses one that isn't ours or is from a newer format; in one that is, an
    /// entry that can't be right is skipped and named, and the rest read.
    pub fn read(file: Map<String, Value>) -> Result<(Self, Skipped), SettingsFileError> {
        let mut skipped = Skipped::default();
        let mut content = Self::default();
        if file.get("format").and_then(Value::as_str) != Some(FORMAT) {
            return Err(SettingsFileError::NotASettingsFile);
        }
        match file.get("formatVersion").and_then(Value::as_u64) {
            Some(FORMAT_VERSION) => {}
            Some(version) if version > FORMAT_VERSION => return Err(SettingsFileError::NewerFormat),
            _ => return Err(SettingsFileError::NotASettingsFile),
        }
        let mut sections = BTreeMap::new();
        let mut same_system = true;
        if let Some(mut fields) = Fields::of(Value::Object(file), "", &mut skipped) {
            for about in ["format", "formatVersion", "appVersion", "savedAt"] {
                fields.take(about);
            }
            same_system = fields.text("system").as_deref() == Some(std::env::consts::OS);
            for section in ["settings", "shortcuts", "locationLetters", "servers"] {
                if let Some(value) = fields.take(section) {
                    sections.insert(section, value);
                }
            }
            for section in [
                "favorites",
                "openRules",
                "sendToApps",
                "multiRenamePresets",
                "syncPresets",
                "themes",
            ] {
                sections.insert(section, Value::Array(fields.list(section)));
            }
            fields.finish();
        }
        for (section, value) in sections {
            match (section, value) {
                ("settings", Value::Object(map)) => content.read_settings(map, same_system, &mut skipped),
                ("shortcuts", Value::Object(map)) => content.read_shortcuts(map, same_system, &mut skipped),
                ("locationLetters", Value::Object(map)) => content.read_letters(map, &mut skipped),
                ("servers", value) => content.servers = Servers::read(value, &mut skipped),
                ("settings" | "shortcuts" | "locationLetters", _) => skipped.add(section, SettingsSkipReason::Invalid),
                ("openRules", Value::Array(list)) => content.open_rules = list,
                ("sendToApps", Value::Array(list)) => content.send_to_apps = list,
                (_, Value::Array(list)) => {
                    for entry in list {
                        content.read_entry(section, entry, same_system, &mut skipped);
                    }
                }
                _ => skipped.add(section, SettingsSkipReason::Invalid),
            }
        }
        Ok((content, skipped))
    }

    fn read_settings(&mut self, map: Map<String, Value>, same_system: bool, skipped: &mut Skipped) {
        for (id, value) in map {
            match sorting::setting(&id) {
                None if sorting::is_retired(&id) => {}
                None => skipped.add(&id, SettingsSkipReason::Unknown),
                Some(Sort::StaysHere) => skipped.add(&id, SettingsSkipReason::NotImported),
                Some(_) if !is_setting_value(&id, &value) => skipped.add(&id, SettingsSkipReason::Invalid),
                Some(_) if id == SYSTEM_WIDE_KEYS && !same_system => skipped.add(&id, SettingsSkipReason::OtherSystem),
                Some(Sort::Travels) => self.settings.push((id, value)),
                Some(Sort::SetYourself) => self.set_yourself.push((id, value)),
            }
        }
    }

    fn read_shortcuts(&mut self, map: Map<String, Value>, same_system: bool, skipped: &mut Skipped) {
        if map.is_empty() {
            return;
        }
        if !same_system || map.len() > MAX_ENTRIES {
            let reason = if same_system {
                SettingsSkipReason::Invalid
            } else {
                SettingsSkipReason::OtherSystem
            };
            skipped.add("shortcuts", reason);
            return;
        }
        for (id, value) in map {
            match serde_json::from_value::<Vec<String>>(value) {
                Ok(keys) if keys.len() <= 20 && keys.iter().all(|key| key.len() <= 100 && is_plain_text(key)) => {
                    self.shortcuts.push((id, keys));
                }
                _ => skipped.add(&id, SettingsSkipReason::Invalid),
            }
        }
    }

    fn read_letters(&mut self, map: Map<String, Value>, skipped: &mut Skipped) {
        for (id, value) in map {
            match value.as_str().and_then(letter) {
                Some(letter) if is_plain_text(&id) && self.letters.len() < MAX_ENTRIES => {
                    self.letters.insert(VolumeId::from_wire(id), letter);
                }
                _ => skipped.add(&format!("locationLetters.{id}"), SettingsSkipReason::Invalid),
            }
        }
    }

    fn read_entry(&mut self, section: &str, entry: Value, same_system: bool, skipped: &mut Skipped) {
        let Some(mut fields) = Fields::of(entry, section, skipped) else {
            return;
        };
        let read = match section {
            "favorites" => favorite_in(&mut fields).map(|favorite| {
                if same_system || favorite.path.contains("://") {
                    self.favorites.push(favorite);
                    None
                } else {
                    Some((favorite.name, SettingsSkipReason::OtherSystem))
                }
            }),
            "multiRenamePresets" => multi_rename_preset_in(&mut fields).map(|preset| {
                self.multi_rename_presets.push(preset);
                None
            }),
            "syncPresets" => sync_preset_in(&mut fields).map(|preset| {
                self.sync_presets.push(preset);
                None
            }),
            _ => theme_in(&mut fields).map(|theme| {
                self.themes.push(theme);
                None
            }),
        };
        fields.finish();
        match read {
            Some(None) => {}
            Some(Some((name, reason))) => skipped.add(&name, reason),
            None => skipped.add(section, SettingsSkipReason::Invalid),
        }
    }
}

/// Whether `value` has a shape a setting can have at all. Whether THIS setting takes it is the
/// registry's to say, except for the one Rust itself gives a meaning to.
fn is_setting_value(id: &str, value: &Value) -> bool {
    match value {
        Value::Bool(_) | Value::Number(_) => true,
        // One selects a theme by file name; a bare name is all a file may say.
        Value::String(text) if id == crate::themes::selection::SETTING_ID => matches!(
            Selection::parse(text),
            Selection::House | Selection::BuiltIn(_) | Selection::File(_)
        ),
        // One record per provider, and nobody sees more of it than its name. The file's own limit holds.
        Value::String(text) if id == AI_PROVIDER_SETUPS => !text.contains('\0'),
        Value::String(text) => text.len() <= MAX_TEXT && !text.contains('\0'),
        Value::Array(list) => {
            list.len() <= MAX_ENTRIES && list.iter().all(|item| item.as_str().is_some_and(is_plain_text))
        }
        Value::Null | Value::Object(_) => false,
    }
}

fn letter(text: &str) -> Option<String> {
    let mut chars = text.chars();
    match (chars.next(), chars.next()) {
        (Some(letter @ 'A'..='Z'), None) => Some(letter.to_string()),
        _ => None,
    }
}

/// An absolute place as Cmdr spells one, without a password in it.
fn place(text: &str) -> Option<String> {
    AppPathBuf::from_wire(text).ok()?;
    Some(address::path(text))
}

fn favorite_in(fields: &mut Fields<'_>) -> Option<Favorite> {
    let name = fields.text("name");
    let written = fields.text("path");
    let at_home = (written.as_deref()).is_some_and(|path| path == "~" || path.starts_with("~/"));
    // Before `~` opens up: Windows' own path type folds a `..` away, so it could no longer be refused.
    let written = written.filter(|path| !path.split(['/', '\\']).any(|part| part == ".."));
    let path = written.and_then(|path| place(&tilde::expand_tilde(&path)));
    let shortcut = fields.text("letter").and_then(|text| letter(&text));
    let volume = fields.typed::<FavoriteVolume>("volume");
    let path = path?;
    let volume = volume.map(|volume| FavoriteVolume {
        root: address::path(&volume.root),
        ..volume
    });
    let on_its_volume = |volume: &FavoriteVolume| path_under(&path, &volume.root).is_some();
    // The home folder can be on another drive here than where the file comes from.
    let volume = volume.filter(|volume| !at_home || on_its_volume(volume));
    if volume.as_ref().is_some_and(|volume| !on_its_volume(volume)) {
        return None;
    }
    let name = name
        .map(|name| address::name(name.trim()))
        .filter(|name| !name.is_empty())?;
    Some(Favorite {
        id: uuid::Uuid::new_v4().to_string(),
        path,
        name,
        shortcut,
        volume,
    })
}

fn multi_rename_preset_in(fields: &mut Fields<'_>) -> Option<MultiRenamePreset> {
    let name = fields.text("name");
    let spec = fields.typed("spec");
    Some(MultiRenamePreset {
        id: String::new(),
        name: name.filter(|name| !name.trim().is_empty())?,
        spec: spec?,
    })
}

/// ❗ A preset with a folder that doesn't read is dropped whole: without the folder it would take
/// whatever a pane shows, and a sync deletes.
fn sync_preset_in(fields: &mut Fields<'_>) -> Option<SyncPreset> {
    let name = fields.text("name");
    let left = side_in(fields, "left");
    let right = side_in(fields, "right");
    let mode = fields.typed("mode");
    let options = fields.typed("options");
    Some(SyncPreset {
        id: String::new(),
        name: name.filter(|name| !name.trim().is_empty())?,
        left: left?,
        right: right?,
        mode: mode?,
        options: options?,
    })
}

fn side_in(fields: &mut Fields<'_>, side: &str) -> Option<Option<SyncLocation>> {
    let Some(value) = fields.take(side) else {
        return Some(None);
    };
    let location = typed::<SyncLocation>(value, &format!("syncPresets.{side}"), fields.skipped())?;
    Some(Some(SyncLocation {
        path: place(&location.path)?,
        ..location
    }))
}

fn theme_in(fields: &mut Fields<'_>) -> Option<Theme> {
    let file = fields
        .text("file")
        .filter(|file| is_bare_theme_file_name(file) && !file.starts_with('.') && file.len() <= 200);
    let text = match fields.take("text") {
        Some(Value::String(text)) if text.len() <= crate::themes::read::MAX_BYTES as usize => Some(text),
        _ => None,
    };
    Some(Theme {
        file: file?,
        text: text?,
    })
}

#[cfg(test)]
#[path = "content_tests.rs"]
mod tests;
