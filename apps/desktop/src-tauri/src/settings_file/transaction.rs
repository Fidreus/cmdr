//! Changing several of Cmdr's files as one: all of them, or none.
//!
//! 1. Copy every file an import may touch into a backup folder of its own, synced, with a manifest.
//! 2. Write the record (`settings-import.json`) that names the backup. From here until it's gone, an
//!    import is under way.
//! 3. Run the steps. One that doesn't work takes itself and every step before it back, last first.
//! 4. Remove the record. ❗ That is the moment the import counts.
//!
//! A launch that finds the record ([`finish_interrupted`]) puts the backup back before anything reads
//! a store: the app was killed between 2 and 4, or step 3's undo didn't land either. While the app
//! runs on after such an undo, [`keep_taking_back`] tries again until it lands.

use std::fs;
use std::io::{self, Write};
use std::path::{Component, Path, PathBuf};

use serde::{Deserialize, Serialize};

use super::wire::SettingsFileError;

const LOG_TARGET: &str = "settings_file";
/// Where the backups are, in the data folder.
pub const BACKUPS_FOLDER: &str = "settings-backups";
const RECORD: &str = "settings-import.json";
const MANIFEST: &str = "manifest.json";
/// How many backups stay. Each is a few kB.
const KEPT_BACKUPS: usize = 5;

/// A step didn't work. Why is in the log.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct StepFailed;

/// One store's part of an import.
pub trait Step {
    /// Makes the change, on disk by the time it answers.
    fn apply(&mut self) -> Result<(), StepFailed>;
    /// Takes back whatever [`Step::apply`] did, a half-made change included. Called again after a
    /// refusal, it finishes what's left and leaves alone what changed since.
    fn undo(&mut self) -> Result<(), StepFailed>;
}

/// One file as it was before the import.
#[derive(Debug, Serialize, Deserialize)]
struct Before {
    /// Relative to the data folder, `/` between names.
    file: String,
    /// The copy's name in the backup folder, or `None` for a file that wasn't there.
    copy: Option<String>,
}

#[derive(Debug, Serialize, Deserialize)]
struct Record {
    /// The backup folder's name in [`BACKUPS_FOLDER`].
    backup: String,
}

/// Runs `steps` as one change. `files` are the data folder's files they may touch, relative to it;
/// `backup` is the new folder's name in [`BACKUPS_FOLDER`].
pub fn run<S: Step + ?Sized>(
    data_dir: &Path,
    backup: &str,
    files: &[String],
    steps: &mut [Box<S>],
) -> Result<(), SettingsFileError> {
    let record = data_dir.join(RECORD);
    // An import that isn't all out yet: its backup is the good one, and the record can name only one.
    if record.symlink_metadata().is_ok() {
        return Err(SettingsFileError::NotReady);
    }
    let folder = data_dir.join(BACKUPS_FOLDER).join(backup);
    let no_backup = |e: io::Error| {
        log::warn!(target: LOG_TARGET, "couldn't back up the settings: {:?}", e.kind());
        SettingsFileError::NoBackup
    };
    // Never into a folder that's there: it could be an older backup.
    fs::create_dir_all(data_dir.join(BACKUPS_FOLDER))
        .and_then(|()| fs::create_dir(&folder))
        .map_err(no_backup)?;
    back_up(data_dir, &folder, files).map_err(|e| {
        // Half a backup is no backup, and nothing names it yet.
        let _ = cmdr_fs::dir_read::remove_dir_all(&folder);
        no_backup(e)
    })?;
    write_json(
        &record,
        &Record {
            backup: backup.to_string(),
        },
    )
    .map_err(|e| {
        log::warn!(target: LOG_TARGET, "couldn't write the import's record: {:?}", e.kind());
        let _ = fs::remove_file(&record);
        SettingsFileError::NoBackup
    })?;
    for at in 0..steps.len() {
        if steps[at].apply().is_ok() {
            continue;
        }
        log::warn!(target: LOG_TARGET, "step {at} of the import didn't work, taking it back");
        return Err(take_back(&record, &mut steps[..=at]));
    }
    if let Err(e) = remove_record(&record) {
        log::warn!(target: LOG_TARGET, "couldn't close the import: {:?}", e.kind());
        return Err(take_back(&record, steps));
    }
    prune(&data_dir.join(BACKUPS_FOLDER), backup);
    Ok(())
}

/// Goes on with an undo that didn't land ([`SettingsFileError::NotUndone`]): `wait`, try, and so on
/// until everything is out and the record is gone. ❗ With the record left in place, the next launch
/// would take back whatever the person changes from here on, too.
pub fn keep_taking_back<S: Step + ?Sized>(data_dir: &Path, steps: &mut [Box<S>], mut wait: impl FnMut()) {
    loop {
        wait();
        if take_back(&data_dir.join(RECORD), steps) == SettingsFileError::Undone {
            log::info!(target: LOG_TARGET, "took the import back after all");
            return;
        }
    }
}

fn take_back<S: Step + ?Sized>(record: &Path, steps: &mut [Box<S>]) -> SettingsFileError {
    // Every one gets its turn, whatever the others answer.
    let mut undone = true;
    for step in steps.iter_mut().rev() {
        undone &= step.undo().is_ok();
    }
    if undone && remove_record(record).is_ok() {
        return SettingsFileError::Undone;
    }
    log::warn!(target: LOG_TARGET, "couldn't take the import back yet; trying again, and the next launch does it from the backup");
    SettingsFileError::NotUndone
}

/// Puts the backup back when the last session ended with an import under way. Answers whether there
/// was one. ❗ Before anything loads a store, and after the instance lock.
///
/// A copy that doesn't go back keeps the record, so the next launch tries again. A backup that's gone
/// or unreadable as one never will, so it takes the record along: kept, it would undo a later change.
pub fn finish_interrupted(data_dir: &Path) -> bool {
    let record = data_dir.join(RECORD);
    let bytes = match fs::read(&record) {
        Ok(bytes) => bytes,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return false,
        Err(e) => {
            log::warn!(target: LOG_TARGET, "couldn't read an import's record: {:?}", e.kind());
            return true;
        }
    };
    let backup = serde_json::from_slice::<Record>(&bytes)
        .ok()
        .map(|record| record.backup)
        .filter(|name| is_plain_relative(name));
    let restored = backup
        .ok_or_else(|| io::Error::from(io::ErrorKind::InvalidData))
        .and_then(|backup| restore(data_dir, &data_dir.join(BACKUPS_FOLDER).join(backup)));
    match restored.and_then(|()| remove_record(&record)) {
        Ok(()) => log::info!(target: LOG_TARGET, "took back an import the last session didn't finish"),
        Err(e) => {
            log::warn!(target: LOG_TARGET, "couldn't take back an unfinished import: {:?}", e.kind());
            if is_hopeless(&e)
                && let Err(e) = remove_record(&record)
            {
                log::warn!(target: LOG_TARGET, "couldn't drop its record: {:?}", e.kind());
            }
        }
    }
    true
}

fn back_up(data_dir: &Path, folder: &Path, files: &[String]) -> io::Result<()> {
    let mut manifest = Vec::with_capacity(files.len());
    for (at, file) in files.iter().enumerate() {
        let copy = match fs::read(data_dir.join(file)) {
            Ok(bytes) => {
                // The store's own name, so a person looking in the folder knows what's what.
                let name = file.rsplit('/').next().unwrap_or(file);
                let name = if manifest
                    .iter()
                    .any(|before: &Before| before.copy.as_deref() == Some(name))
                {
                    format!("{at}-{name}")
                } else {
                    name.to_string()
                };
                write_synced(&folder.join(&name), &bytes)?;
                Some(name)
            }
            Err(e) if e.kind() == io::ErrorKind::NotFound => None,
            Err(e) => return Err(e),
        };
        manifest.push(Before {
            file: file.clone(),
            copy,
        });
    }
    write_json(&folder.join(MANIFEST), &manifest)
}

/// Whether a backup that answered `error` answers the same at every launch: it's gone, or isn't one.
fn is_hopeless(error: &io::Error) -> bool {
    matches!(
        error.kind(),
        io::ErrorKind::NotFound | io::ErrorKind::InvalidData | io::ErrorKind::UnexpectedEof
    )
}

/// Every file as the manifest in `folder` has it. Tries each one, and answers the first refusal,
/// one that another launch may get past before one it can't.
fn restore(data_dir: &Path, folder: &Path) -> io::Result<()> {
    let manifest: Vec<Before> = serde_json::from_slice(&fs::read(folder.join(MANIFEST))?)?;
    let mut outcome = Ok(());
    for before in manifest {
        let one = restore_one(data_dir, folder, &before);
        if outcome.as_ref().map_or_else(is_hopeless, |()| true) && one.is_err() {
            outcome = one;
        }
    }
    outcome
}

fn restore_one(data_dir: &Path, folder: &Path, before: &Before) -> io::Result<()> {
    if !is_plain_relative(&before.file) || !before.copy.as_deref().is_none_or(is_plain_relative) {
        return Err(io::ErrorKind::InvalidData.into());
    }
    let file = data_dir.join(&before.file);
    let Some(copy) = &before.copy else {
        return match fs::remove_file(&file) {
            Err(e) if e.kind() != io::ErrorKind::NotFound => Err(e),
            _ => Ok(()),
        };
    };
    let bytes = fs::read(folder.join(copy))?;
    if fs::read(&file).is_ok_and(|now| now == bytes) {
        return Ok(());
    }
    let text = String::from_utf8(bytes).map_err(|_| io::Error::from(io::ErrorKind::InvalidData))?;
    cmdr_fs::durable::durable_write_json(&file, &file.with_extension("json.tmp"), &text)
}

/// Whether `text` names something below the folder it's joined to, on every OS.
fn is_plain_relative(text: &str) -> bool {
    !text.is_empty()
        && !text.contains(['\\', ':'])
        && Path::new(text)
            .components()
            .all(|part| matches!(part, Component::Normal(_)))
}

fn write_synced(path: &Path, bytes: &[u8]) -> io::Result<()> {
    let mut file = fs::OpenOptions::new().write(true).create_new(true).open(path)?;
    file.write_all(bytes)?;
    file.sync_all()
}

fn write_json<T: Serialize>(path: &Path, value: &T) -> io::Result<()> {
    let text = serde_json::to_string_pretty(value)?;
    cmdr_fs::durable::durable_write_json(path, &path.with_extension("json.tmp"), &text)
}

/// Removes the record for good: gone from the folder on disk too, or a power cut could bring it
/// back and undo an import that counted.
fn remove_record(record: &Path) -> io::Result<()> {
    match fs::remove_file(record) {
        Err(e) if e.kind() != io::ErrorKind::NotFound => return Err(e),
        _ => {}
    }
    if let Some(folder) = record.parent() {
        // Some file systems can't sync a folder; the removal stands all the same.
        let _ =
            cmdr_fs::durable::open_dir_to_sync(folder).and_then(|folder| cmdr_fs::durable::sync_dir_to_drive(&folder));
    }
    Ok(())
}

/// Keeps the newest [`KEPT_BACKUPS`] backups. Only folders named like one go; `newest` never does.
fn prune(backups: &Path, newest: &str) {
    let Ok(entries) = cmdr_fs::dir_read::read_dir(backups) else {
        return;
    };
    let mut names: Vec<String> = entries
        .flatten()
        .filter(|entry| entry.file_type().is_ok_and(|kind| kind.is_dir()))
        .filter_map(|entry| entry.file_name().into_string().ok())
        .filter(|name| is_backup_name(name) && name != newest)
        .collect();
    names.sort_unstable();
    let gone = names.len().saturating_sub(KEPT_BACKUPS - 1);
    for name in names.into_iter().take(gone) {
        if let Err(e) = cmdr_fs::dir_read::remove_dir_all(backups.join(&name)) {
            log::warn!(target: LOG_TARGET, "couldn't remove an old settings backup: {:?}", e.kind());
        }
    }
}

/// A name for a new backup in `data_dir`: the local time, so names sort by age.
pub fn new_backup_name(data_dir: &Path) -> String {
    let now = jiff::tz::TimeZone::system()
        .to_datetime(jiff::Timestamp::now())
        .strftime("%Y-%m-%d_%H-%M-%S")
        .to_string();
    let backups = data_dir.join(BACKUPS_FOLDER);
    // Two in one second: `symlink_metadata`, so a dangling link counts as taken too.
    let taken = |name: &str| backups.join(name).symlink_metadata().is_ok();
    if !taken(&now) {
        return now;
    }
    (2..)
        .map(|n| format!("{now}-{n}"))
        .find(|name| !taken(name))
        .unwrap_or(now)
}

fn is_backup_name(name: &str) -> bool {
    let shape = b"0000-00-00_00-00-00";
    name.len() >= shape.len()
        && name.bytes().zip(shape).all(|(byte, expected)| {
            if *expected == b'0' {
                byte.is_ascii_digit()
            } else {
                byte == *expected
            }
        })
}

/// The path of the backup `name`, for the dialog to say.
pub fn backup_folder(data_dir: &Path, name: &str) -> PathBuf {
    data_dir.join(BACKUPS_FOLDER).join(name)
}

#[cfg(test)]
#[path = "transaction_tests.rs"]
mod tests;
