//! A tree held in a map, which the walk's tests scan in a server's place.

use std::collections::HashMap;
use std::sync::Mutex;

use super::*;
use crate::ignore_poison::IgnorePoison;

/// A tree with no server under it: a map of directory path to its children.
pub(super) struct FakeTree {
    pub(super) dirs: HashMap<String, Vec<FileEntry>>,
    pub(super) files: HashMap<String, u64>,
    /// Every path the walk asked about, so a cell can hold it to one listing
    /// per directory and no stat per child.
    pub(super) asked: Mutex<Vec<String>>,
    /// What `ScanSource::keeps_files` answers.
    pub(super) keeps_files: bool,
    /// Paths whose next read (a listing or a stat) fails as a dropped session
    /// would, once each.
    pub(super) drops_at: Mutex<Vec<String>>,
    /// Folders the account may not list.
    pub(super) closed: Vec<String>,
    /// What `ScanSource::rows_answer_for_a_stat` answers.
    pub(super) rows_answer: bool,
    /// How many entries a pane shows of any folder, for `ScanSource::shown_entry_count`.
    pub(super) shown: Option<usize>,
    /// Names whose row says less than their stat.
    pub(super) short_rows: Vec<String>,
    /// Every path it was asked to stat.
    pub(super) statted: Mutex<Vec<String>>,
}

impl FakeTree {
    pub(super) fn new() -> Self {
        Self {
            dirs: HashMap::new(),
            files: HashMap::new(),
            asked: Mutex::new(Vec::new()),
            keeps_files: false,
            drops_at: Mutex::new(Vec::new()),
            closed: Vec::new(),
            rows_answer: false,
            shown: None,
            short_rows: Vec::new(),
            statted: Mutex::new(Vec::new()),
        }
    }

    /// The next read of `path` fails as a dropped session would, once.
    pub(super) fn dropping_at(self, path: &str) -> Self {
        self.drops_at.lock_ignore_poison().push(path.to_string());
        self
    }

    pub(super) fn drop_if_armed(&self, key: &str) -> Result<(), VolumeError> {
        let mut armed = self.drops_at.lock_ignore_poison();
        match armed.iter().position(|p| p == key) {
            Some(at) => {
                armed.remove(at);
                Err(VolumeError::DeviceDisconnected("the session is down".into()))
            }
            None => Ok(()),
        }
    }

    pub(super) fn with_dir(mut self, path: &str, children: &[(&str, bool, u64)]) -> Self {
        let entries = children
            .iter()
            .map(|(name, is_dir, size)| {
                let child = format!("{}/{name}", path.trim_end_matches('/'));
                let mut entry = FileEntry::test_row(name, child, *is_dir, false);
                entry.size = (!*is_dir).then_some(*size);
                entry.modified_at = (!*is_dir).then_some(DATED_FROM + *size);
                entry
            })
            .collect();
        self.dirs.insert(path.to_string(), entries);
        for (name, is_dir, size) in children {
            if !is_dir {
                self.files
                    .insert(format!("{}/{name}", path.trim_end_matches('/')), *size);
            }
        }
        self
    }

    /// Adds one SYMLINKED directory child to an existing directory. The target
    /// is a real directory in the map, so a walk that follows the link would
    /// find something to count.
    pub(super) fn with_symlinked_dir(mut self, parent: &str, name: &str) -> Self {
        let child = format!("{}/{name}", parent.trim_end_matches('/'));
        let entry = FileEntry::test_row(name, child, true, true);
        self.dirs.entry(parent.to_string()).or_default().push(entry);
        self
    }

    pub(super) fn listings_of(&self, path: &str) -> usize {
        self.asked.lock_ignore_poison().iter().filter(|p| *p == path).count()
    }
}

impl ScanSource for FakeTree {
    fn scan_stat<'a>(&'a self, path: &'a AppPath) -> Walking<'a, FileEntry> {
        Box::pin(async move {
            let key = path.as_str().to_string();
            self.statted.lock_ignore_poison().push(key.clone());
            self.drop_if_armed(&key)?;
            let name = path
                .file_name()
                .map(|name| name.as_str().to_owned())
                .unwrap_or_default();
            if self.dirs.contains_key(&key) {
                return Ok(FileEntry::test_row(name, key, true, false));
            }
            match self.files.get(&key) {
                Some(size) => {
                    let mut entry = FileEntry::test_row(name, key, false, false);
                    entry.size = Some(*size);
                    entry.modified_at = Some(DATED_FROM + *size);
                    Ok(entry)
                }
                None => Err(VolumeError::NotFound(key)),
            }
        })
    }

    fn scan_list<'a>(&'a self, path: &'a AppPath) -> Walking<'a, Vec<FileEntry>> {
        Box::pin(async move {
            let key = path.as_str().to_string();
            self.asked.lock_ignore_poison().push(key.clone());
            self.drop_if_armed(&key)?;
            if self.closed.contains(&key) {
                return Err(VolumeError::PermissionDenied {
                    path: key,
                    raw_os_error: None,
                });
            }
            self.dirs.get(&key).cloned().ok_or(VolumeError::NotFound(key))
        })
    }

    fn keeps_files(&self) -> bool {
        self.keeps_files
    }

    fn rows_answer_for_a_stat(&self) -> bool {
        self.rows_answer
    }

    fn row_leaves_something_out(&self, row: &FileEntry) -> bool {
        self.short_rows.iter().any(|name| *name == *row.name.wire())
    }

    fn shown_entry_count(&self, _folder: &AppPath) -> Option<usize> {
        self.shown
    }
}

/// Every fake file's date is this plus its size, so a cell can tell them apart.
pub(super) const DATED_FROM: u64 = 1_700_000_000;
