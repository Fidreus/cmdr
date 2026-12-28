//! Settings files: everything a person set up in Cmdr, saved as one file without passwords and keys,
//! and taken back in. `sorting.rs` says what goes in, both ways.
//!
//! An import goes through three doors, each off the main thread:
//!
//! 1. [`read`] takes the file in, once, and hands the frontend the values its registries judge.
//! 2. [`review`] takes those verdicts, which can only take things away, settles exactly what would
//!    happen, and answers it as a summary.
//! 3. [`apply`] does what the summary said, as one change (`transaction.rs`).
//!
//! ❗ The file is never read twice, and no value comes back from the frontend: what the person agreed
//! to is what this module holds.

mod address;
mod content;
mod gather;
mod plan;
mod platform;
mod servers;
mod skipped;
mod sorting;
mod steps;
mod strict_json;
mod transaction;
mod wire;

use std::path::Path;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};

use cmdr_fs::ignore_poison::IgnorePoison;
use serde::Serialize;
use tauri::{AppHandle, Emitter, Runtime};

use content::Content;
use plan::Plan;
use skipped::Skipped;
pub use wire::*;

/// What [`Pending`] holds between two doors.
enum Stage {
    /// Read, waiting for the registries' verdicts.
    Read(Box<(Content, Skipped)>),
    /// Settled, waiting for the person's yes.
    Reviewed(Box<Plan>),
}

/// The import a person is going through, as Tauri state: one at a time, and picking another file
/// replaces it.
#[derive(Default)]
pub struct SettingsImport {
    pending: Mutex<Option<Pending>>,
    applying: AtomicBool,
}

struct Pending {
    token: String,
    stage: Stage,
}

impl SettingsImport {
    /// Takes the pending import when it's `token`'s.
    fn take(&self, token: &str) -> Result<Stage, SettingsFileError> {
        self.pending
            .lock_ignore_poison()
            .take_if(|pending| pending.token == token)
            .map(|pending| pending.stage)
            .ok_or(SettingsFileError::Outdated)
    }

    fn hold(&self, token: String, stage: Stage) {
        *self.pending.lock_ignore_poison() = Some(Pending { token, stage });
    }

    /// The right to apply an import, until the answer is dropped.
    fn start_applying(&self) -> Result<Applying<'_>, SettingsFileError> {
        if self.applying.swap(true, Ordering::SeqCst) {
            return Err(SettingsFileError::Busy);
        }
        Ok(Applying(&self.applying))
    }
}

/// Ends the right however the import ends.
struct Applying<'a>(&'a AtomicBool);

impl Drop for Applying<'_> {
    fn drop(&mut self) {
        self.0.store(false, Ordering::SeqCst);
    }
}

/// Saves everything the person set up to `path`, replacing what's there only once the new file is
/// whole. Blocking.
pub fn export<R: Runtime>(app: &AppHandle<R>, path: &Path) -> Result<SettingsExportReport, SettingsFileError> {
    let (sections, themes_left_out) = gather::sections(app)?;
    let version = app.package_info().version.to_string();
    let text = content::write(&sections, &version, &cmdr_fs::timestamps::now_rfc3339())
        .map_err(|_| SettingsFileError::NotWritten)?;
    write_over(path, &text).map_err(|e| {
        log::warn!(target: "settings_file", "couldn't save the settings file: {:?}", e.kind());
        SettingsFileError::NotWritten
    })?;
    Ok(SettingsExportReport { themes_left_out })
}

/// Writes `text` beside `path` and renames it over, so a crash or a full disk leaves the old file.
fn write_over(path: &Path, text: &str) -> std::io::Result<()> {
    let name = path
        .file_name()
        .ok_or(std::io::ErrorKind::InvalidInput)?
        .to_string_lossy();
    let short: String = name.chars().take(60).collect();
    let temp = path.with_file_name(format!(".{short}.cmdr-{}.tmp", uuid::Uuid::new_v4().simple()));
    cmdr_fs::durable::durable_write_json(path, &temp, text).inspect_err(|_| {
        let _ = std::fs::remove_file(&temp);
    })
}

/// Reads the file at `path`, and answers what the frontend has to judge. Blocking.
pub fn read(import: &SettingsImport, path: &Path) -> Result<SettingsFileToCheck, SettingsFileError> {
    let file = strict_json::parse(&strict_json::read_bounded(path)?)?;
    let (content, skipped) = Content::read(file)?;
    let to_check = SettingsFileToCheck {
        token: uuid::Uuid::new_v4().to_string(),
        settings: content
            .settings
            .iter()
            .chain(&content.set_yourself)
            .filter_map(|(id, value)| FileSetting::new(id, value))
            .collect(),
        shortcuts: content
            .shortcuts
            .iter()
            .map(|(command_id, keys)| FileShortcut {
                command_id: command_id.clone(),
                keys: keys.clone(),
            })
            .collect(),
    };
    import.hold(to_check.token.clone(), Stage::Read(Box::new((content, skipped))));
    Ok(to_check)
}

/// Settles what the import `token` does, from the file and what the registries said about each value,
/// and answers it for the person to read. ❗ A value without a verdict counts as invalid. Blocking.
pub fn review<R: Runtime>(
    app: &AppHandle<R>,
    import: &SettingsImport,
    token: &str,
    settings: &[CheckedFileValue],
    shortcuts: &[CheckedFileValue],
) -> Result<SettingsImportSummary, SettingsFileError> {
    let Stage::Read(read) = import.take(token)? else {
        return Err(SettingsFileError::Outdated);
    };
    let data_dir = crate::config::resolved_app_data_dir(app).map_err(|_| SettingsFileError::NotReady)?;
    let (content, skipped) = *read;
    let verdicts = plan::Verdicts { settings, shortcuts };
    let policy = crate::managed_policy::current();
    let (plan, summary) = plan::settle(content, skipped, &verdicts, &policy, &data_dir, token);
    import.hold(token.to_string(), Stage::Reviewed(Box::new(plan)));
    Ok(summary)
}

/// Does what the summary of `token` said: all of it, or nothing. Answers the backup's folder.
/// Blocking.
pub fn apply<R: Runtime>(
    app: &AppHandle<R>,
    import: &SettingsImport,
    token: &str,
) -> Result<String, SettingsFileError> {
    let Stage::Reviewed(plan) = import.take(token)? else {
        return Err(SettingsFileError::Outdated);
    };
    let _applying = import.start_applying()?;
    let data_dir = crate::config::resolved_app_data_dir(app).map_err(|_| SettingsFileError::NotReady)?;
    let store = |file| steps::plugin_store(app, file).ok_or(SettingsFileError::NotReady);
    let applied = plan.apply(plan::Live {
        settings: store("settings.json")?,
        shortcuts: store("shortcuts.json")?,
        data_dir: data_dir.clone(),
    });
    // Servers and favorites that went in and came back out were listed for a moment.
    let applied = applied.inspect_err(|_| crate::volume_broadcast::emit_volumes_changed())?;
    tell_windows(app, &applied);
    Ok(transaction::backup_folder(&data_dir, &applied.backup)
        .to_string_lossy()
        .into_owned())
}

/// `settings:changed`, as `lib/settings/settings-store.ts` sends and hears it.
#[derive(Clone, Serialize)]
struct SettingChanged<'a> {
    id: &'a str,
    value: &'a serde_json::Value,
    explicit: bool,
}

/// `shortcuts:changed`, as `lib/shortcuts/shortcuts-store.ts` sends and hears it.
#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct ShortcutsChanged<'a> {
    sender_id: &'a str,
    command_id: &'a str,
    shortcuts: &'a serde_json::Value,
}

/// Every window takes the new values the way it takes another window's change, so they apply at once.
/// After the import counts, ❌ never during it: a window that acted on a value taken back would keep it.
fn tell_windows<R: Runtime>(app: &AppHandle<R>, applied: &Plan) {
    for (id, value) in &applied.settings {
        let explicit = true;
        warn_unsent(app.emit("settings:changed", SettingChanged { id, value, explicit }));
    }
    for (command_id, shortcuts) in &applied.shortcuts {
        let sender_id = "settings-import";
        warn_unsent(app.emit(
            "shortcuts:changed",
            ShortcutsChanged {
                sender_id,
                command_id,
                shortcuts,
            },
        ));
    }
    crate::volume_broadcast::emit_volumes_changed();
}

fn warn_unsent(sent: tauri::Result<()>) {
    if let Err(e) = sent {
        log::warn!(target: "settings_file", "a window didn't hear about an imported value: {e}");
    }
}

/// Takes back an import the last session didn't finish. ❗ In `setup()`, after the instance lock and
/// before anything loads a store.
pub fn finish_interrupted<R: Runtime>(app: &AppHandle<R>) {
    if let Ok(data_dir) = crate::config::resolved_app_data_dir(app) {
        transaction::finish_interrupted(&data_dir);
    }
}
