//! The versions first opened, kept for undo: `<dir>/<log entry id>`, plus `<log entry id>.ended` holding
//! when the session ended. Best effort by design: the folder sits in the OS temp dir, so a missing
//! original is a normal answer everywhere.

use std::collections::HashSet;
use std::io;
use std::path::{Path, PathBuf};
use std::time::Duration;

use cmdr_fs::{dir_read, disk, private_file};

use crate::files::{hash_file, private_copy};
use crate::ids::{ContentHash, LogEntryId, Millis};
use crate::platform;

const ENDED: &str = ".ended";

/// The kept originals, under one folder the host gives. Holds no state, so a clone is the same store.
#[derive(Debug, Clone)]
pub struct Originals {
    dir: PathBuf,
}

/// What [`Originals::expire`] did.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Expired {
    /// The originals it removed. A dormant session's is among them when its hours are up: tell that
    /// session [`Event::OriginalGone`](crate::Event::OriginalGone).
    pub removed: Vec<LogEntryId>,
    /// When the next one is due.
    pub next_due: Option<Millis>,
}

impl Originals {
    /// The originals in `dir`, which is made on first use: an OS that empties its temp folder may take
    /// it away at any time.
    pub fn new(dir: PathBuf) -> Self {
        Self { dir }
    }

    fn path(&self, log_entry: &LogEntryId) -> PathBuf {
        self.dir.join(log_entry.as_str())
    }

    fn marker(&self, log_entry: &LogEntryId) -> PathBuf {
        self.dir.join(format!("{}{ENDED}", log_entry.as_str()))
    }

    /// Keeps `working_copy` as this entry's original
    /// ([`Effect::KeepOriginal`](crate::Effect::KeepOriginal)). The size limit was the session's to
    /// check. On `Err`, nothing is kept, and that's also the answer to a copy that doesn't hold `holds`
    /// (`InvalidData`): somebody saved in it meanwhile.
    pub fn keep(&self, log_entry: &LogEntryId, working_copy: &Path, holds: ContentHash) -> io::Result<()> {
        platform::private_dir(&self.dir)?;
        let kept = self.path(log_entry);
        private_copy(working_copy, &kept)?;
        match hash_file(&kept) {
            Ok((hash, _)) if hash == holds => Ok(()),
            read => {
                self.clear(log_entry);
                Err(read
                    .err()
                    .unwrap_or_else(|| io::Error::from(io::ErrorKind::InvalidData)))
            }
        }
    }

    /// Runs [`Effect::MoveOriginal`](crate::Effect::MoveOriginal). Its last hours, if they had started,
    /// start over. On `Err`, `to` has none.
    pub fn move_to(&self, from: &LogEntryId, to: &LogEntryId) -> io::Result<()> {
        disk::rename(self.path(from), self.path(to))?;
        let _ = disk::remove_file(self.marker(from)); // best effort, as in `clear`
        Ok(())
    }

    /// The kept original, or `None` when there's none any more.
    pub fn find(&self, log_entry: &LogEntryId) -> Option<PathBuf> {
        let path = self.path(log_entry);
        disk::symlink_metadata(&path)
            .is_ok_and(|meta| meta.is_file())
            .then_some(path)
    }

    /// The session ended or went dormant: its last hours start now
    /// ([`Effect::ReleaseOriginal`](crate::Effect::ReleaseOriginal)).
    pub fn release(&self, log_entry: &LogEntryId, now: Millis) -> io::Result<()> {
        if self.find(log_entry).is_none() {
            return Ok(());
        }
        private_file::write_atomically(&self.marker(log_entry), now.0.to_string().as_bytes())
    }

    /// Removes an original ([`Effect::ClearOriginal`](crate::Effect::ClearOriginal)), or does nothing.
    pub fn clear(&self, log_entry: &LogEntryId) {
        // Best effort, both: a leftover expires, or the OS takes it.
        let _ = disk::remove_file(self.path(log_entry));
        let _ = disk::remove_file(self.marker(log_entry));
    }

    /// Removes every original, for a person who deletes everything Cmdr keeps.
    pub fn clear_all(&self) {
        let _ = dir_read::remove_dir_all(&self.dir); // best effort: the OS empties its temp folder too
    }

    /// Removes the originals whose session ended or went dormant more than `keep_for` ago. `in_use`
    /// are the entries of all other sessions, whose originals stay however old. One that's in neither
    /// state (a crash before its marker) starts its last hours now. At launch, and now and then after.
    pub fn expire(&self, in_use: &HashSet<LogEntryId>, keep_for: Duration, now: Millis) -> Expired {
        let keep_for = u64::try_from(keep_for.as_millis()).unwrap_or(u64::MAX);
        let mut expired = Expired {
            removed: Vec::new(),
            next_due: None,
        };
        let Ok(entries) = dir_read::read_dir(&self.dir) else {
            return expired;
        };
        for entry in entries.flatten() {
            let Ok(name) = entry.file_name().into_string() else {
                continue;
            };
            if let Some(owner) = name.strip_suffix(ENDED) {
                let is_alone = LogEntryId::try_from(owner.to_string()).is_ok_and(|id| self.find(&id).is_none());
                if is_alone {
                    let _ = disk::remove_file(entry.path()); // best effort, as in `clear`
                }
                continue;
            }
            let Ok(log_entry) = LogEntryId::try_from(name) else {
                continue;
            };
            if in_use.contains(&log_entry) {
                continue;
            }
            // A clock that went back must not keep an original for years: the end is never after now.
            let ended = self.ended_at(&log_entry).filter(|at| *at <= now).unwrap_or_else(|| {
                let _ = self.release(&log_entry, now); // best effort: the next call tries again
                now
            });
            let due = Millis(ended.0.saturating_add(keep_for));
            if due <= now {
                self.clear(&log_entry);
                expired.removed.push(log_entry);
            } else {
                expired.next_due = Some(expired.next_due.map_or(due, |next| next.min(due)));
            }
        }
        expired
    }

    fn ended_at(&self, log_entry: &LogEntryId) -> Option<Millis> {
        let text = disk::read_to_string(self.marker(log_entry)).ok()?;
        text.parse().ok().map(Millis)
    }
}

#[cfg(test)]
#[path = "originals_test.rs"]
mod tests;
