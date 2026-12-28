//! What crosses IPC for a settings file: what the frontend is asked to check, what the person sees
//! before they say yes, and how it went. ❗ Names out of the file are cleaned first
//! ([`super::skipped::shown`]): the file's author picks them.

use serde::{Deserialize, Serialize};

/// Why saving or reading a settings file, or an import, didn't happen. In every case but
/// `NotUndone` nothing of the person's settings changed.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(tag = "type", rename_all = "camelCase", rename_all_fields = "camelCase")]
pub enum SettingsFileError {
    /// The file couldn't be opened or read.
    Unreadable,
    /// A folder, a pipe, a device: anything but a regular file.
    NotAFile,
    /// Bigger than Cmdr reads.
    TooLarge { max_bytes: u32 },
    /// The disk or server didn't answer in time.
    TimedOut,
    /// Not JSON, or JSON that isn't a Cmdr settings file.
    NotASettingsFile,
    /// JSON with one key twice, or nested deeper than any settings file.
    Malformed,
    /// Saved by a newer Cmdr, in a format this one can't read.
    NewerFormat,
    /// The file couldn't be written where the person picked.
    NotWritten,
    /// The review this answers is gone: another file was picked since, or it was applied already.
    Outdated,
    /// Something moved between the summary and the yes (an organization's lock), so what the person
    /// agreed to isn't what would happen.
    Changed,
    /// Another import is running.
    Busy,
    /// One of the lists has a change that isn't saved yet, or a file that didn't load.
    NotReady,
    /// The backup couldn't be made, so nothing was changed.
    NoBackup,
    /// Applying stopped partway, and everything is back as it was.
    Undone,
    /// Applying stopped partway, and putting things back did too. The next launch finishes it.
    NotUndone,
}

/// A setting's value as the frontend checks it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, specta::Type)]
#[serde(untagged)]
pub enum FileSettingValue {
    Bool(bool),
    Number(f64),
    Text(String),
    List(Vec<String>),
}

/// One setting out of the file.
#[derive(Debug, Clone, PartialEq, Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct FileSetting {
    pub id: String,
    pub value: FileSettingValue,
}

impl FileSetting {
    /// `None` for a value no setting has.
    pub fn new(id: &str, value: &serde_json::Value) -> Option<Self> {
        Some(Self {
            id: id.to_string(),
            value: serde_json::from_value(value.clone()).ok()?,
        })
    }
}

/// One command's keys out of the file.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct FileShortcut {
    pub command_id: String,
    pub keys: Vec<String>,
}

/// What the frontend's own registries have to judge before the summary: the values a settings file
/// holds for settings and shortcuts. The backend keeps the file's content and takes back verdicts
/// only, never values.
#[derive(Debug, Clone, PartialEq, Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct SettingsFileToCheck {
    /// Names this file's review, and nothing else.
    pub token: String,
    pub settings: Vec<FileSetting>,
    pub shortcuts: Vec<FileShortcut>,
}

/// What a registry says about one value.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub enum FileValueVerdict {
    /// Valid, and different from what's in effect here.
    Changes,
    /// Valid, and in effect already.
    Same,
    /// Not a value this setting or command can have here.
    Invalid,
}

/// A verdict on the setting or command `id`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct CheckedFileValue {
    pub id: String,
    pub verdict: FileValueVerdict,
}

/// Something in the file an import leaves to the person.
#[derive(Debug, Clone, PartialEq, Serialize, specta::Type)]
#[serde(tag = "type", rename_all = "camelCase", rename_all_fields = "camelCase")]
pub enum SetYourself {
    /// The setting `id`, and what the file has for it.
    Setting { id: String, value: FileSettingValue },
    /// Rules for which app opens which files.
    OpenRules { count: u32 },
    /// Apps in the "Send to" list.
    SendToApps { count: u32 },
    /// The private key file the server `server` signs in with.
    KeyFile { server: String },
}

/// Why something in the file is skipped.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub enum SettingsSkipReason {
    /// Nothing this Cmdr knows.
    Unknown,
    /// Known, and never taken from a file.
    NotImported,
    /// A value that can't be right.
    Invalid,
    /// Saved on another OS, where it means something else.
    OtherSystem,
    /// The organization manages it.
    Managed,
}

/// One thing in the file that's skipped.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct SettingsSkippedItem {
    pub name: String,
    pub reason: SettingsSkipReason,
}

/// What an import would do, for the person to read and agree to. Exactly this happens.
#[derive(Debug, Clone, PartialEq, Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct SettingsImportSummary {
    pub token: String,
    /// The settings that change, and to what.
    pub settings: Vec<FileSetting>,
    /// The commands whose keys change, and to which.
    pub shortcuts: Vec<FileShortcut>,
    /// What's added, each with its path.
    pub favorites: Vec<String>,
    /// How many places get a picker letter.
    pub letters: u32,
    /// Each with its address, since a name alone could pass for a server the person knows.
    pub servers: Vec<String>,
    pub presets: Vec<String>,
    pub themes: Vec<String>,
    /// How many of the file's favorites, servers, presets, and themes are here already.
    pub already_here: u32,
    pub set_yourself: Vec<SetYourself>,
    pub skipped: Vec<SettingsSkippedItem>,
    /// How many more were skipped than `skipped` names.
    pub more_skipped: u32,
    /// The folder the current settings get copied to before anything changes.
    pub backup_folder: String,
}

/// What an export wrote.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct SettingsExportReport {
    /// Theme files that didn't fit or didn't read, by name.
    pub themes_left_out: Vec<String>,
}
