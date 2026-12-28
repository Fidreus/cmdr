//! "Save settings to a file" and "Import settings" (Settings › Updates & privacy, and the command
//! palette). Pass-throughs to `crate::settings_file`.

use std::path::PathBuf;
use std::time::Duration;

use cmdr_fs::deadline::blocking_typed_result_with_timeout;
use tauri::{AppHandle, Manager};

use crate::settings_file::{
    CheckedFileValue, SettingsExportReport, SettingsFileError, SettingsFileToCheck, SettingsImport,
    SettingsImportSummary,
};
use crate::wire_path;

/// The file is small, but the person may pick a place on a server that takes its time.
const DEADLINE: Duration = Duration::from_secs(15);

/// `path`, an app path a picker answered, as the OS spells it.
fn picked(path: &str) -> Option<PathBuf> {
    wire_path::local(path).ok().flatten()
}

/// Save everything the person set up to `path`, without passwords and keys.
#[tauri::command]
#[specta::specta]
pub async fn export_settings_file(app: AppHandle, path: String) -> Result<SettingsExportReport, SettingsFileError> {
    let path = picked(&path).ok_or(SettingsFileError::NotWritten)?;
    blocking_typed_result_with_timeout(
        DEADLINE,
        || SettingsFileError::TimedOut,
        |_| SettingsFileError::NotWritten,
        move || crate::settings_file::export(&app, &path),
    )
    .await
}

/// Read the settings file at `path`, and answer the values the registries have to judge. Changes
/// nothing.
#[tauri::command]
#[specta::specta]
pub async fn read_settings_file(app: AppHandle, path: String) -> Result<SettingsFileToCheck, SettingsFileError> {
    let path = picked(&path).ok_or(SettingsFileError::Unreadable)?;
    blocking_typed_result_with_timeout(
        DEADLINE,
        || SettingsFileError::TimedOut,
        |_| SettingsFileError::Unreadable,
        move || crate::settings_file::read(&app.state::<SettingsImport>(), &path),
    )
    .await
}

/// Settle what importing the file behind `token` does, given what the registries said, and answer it
/// for the person to read. Changes nothing.
#[tauri::command]
#[specta::specta]
pub async fn review_settings_import(
    app: AppHandle,
    token: String,
    settings: Vec<CheckedFileValue>,
    shortcuts: Vec<CheckedFileValue>,
) -> Result<SettingsImportSummary, SettingsFileError> {
    blocking_typed_result_with_timeout(
        DEADLINE,
        || SettingsFileError::TimedOut,
        |_| SettingsFileError::NotReady,
        move || crate::settings_file::review(&app, &app.state::<SettingsImport>(), &token, &settings, &shortcuts),
    )
    .await
}

/// Do what the summary of `token` said, all of it or nothing, and answer the backup's folder.
///
/// No deadline, on purpose: "timed out" while the import carries on would tell the person nothing
/// changed when it did. Everything it writes is in Cmdr's own data folder.
#[tauri::command]
#[specta::specta]
pub async fn apply_settings_import(app: AppHandle, token: String) -> Result<String, SettingsFileError> {
    tauri::async_runtime::spawn_blocking(move || {
        crate::settings_file::apply(&app, &app.state::<SettingsImport>(), &token)
    })
    .await
    .map_err(|_| SettingsFileError::NotUndone)?
}
