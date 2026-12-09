//! A [`ScanRecorder`] that writes down what it was told, for the cells that pin
//! which entries a backend's copy scan reports and in which path form.

use std::sync::Mutex;

use crate::app_path::{AppPath, AppPathBuf};
use crate::ignore_poison::IgnorePoison;
use crate::volume::{CopyScanResult, ScanRecorder};

/// One call a scan made on its recorder.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub enum Recorded {
    /// A directory, about to be listed.
    Dir(AppPathBuf),
    /// A file and its size.
    File(AppPathBuf, u64),
    /// A subtree counted without a walk: `(path, files, bytes, is_directory)`.
    Subtree(AppPathBuf, usize, u64, bool),
}

impl Recorded {
    /// [`Recorded::Dir`] at wire `path`, a cell's literal (`app_path_of_wire`).
    pub fn dir(path: &str) -> Self {
        Self::Dir(super::app_path_of_wire(path))
    }

    /// [`Recorded::File`] at wire `path`, `size` bytes.
    pub fn file(path: &str, size: u64) -> Self {
        Self::File(super::app_path_of_wire(path), size)
    }

    /// [`Recorded::Subtree`] at wire `path`.
    pub fn subtree(path: &str, files: usize, bytes: u64, is_directory: bool) -> Self {
        Self::Subtree(super::app_path_of_wire(path), files, bytes, is_directory)
    }
}

/// Keeps every call, in arrival order.
// DEFAULT-OK: an empty recording is one nothing has been reported to yet.
#[derive(Default)]
pub struct ScanRecording {
    calls: Mutex<Vec<Recorded>>,
}

impl ScanRecording {
    /// Every call so far, sorted, so a cell compares sets regardless of the
    /// order a backend's listing came back in.
    pub fn sorted(&self) -> Vec<Recorded> {
        let mut calls = self.calls.lock_ignore_poison().clone();
        calls.sort();
        calls
    }
}

impl ScanRecorder for ScanRecording {
    fn file(&self, path: &AppPath, size: u64) {
        self.calls
            .lock_ignore_poison()
            .push(Recorded::File(path.to_owned(), size));
    }

    fn dir(&self, path: &AppPath) {
        self.calls.lock_ignore_poison().push(Recorded::Dir(path.to_owned()));
    }

    fn subtree(&self, path: &AppPath, scan: &CopyScanResult) {
        self.calls.lock_ignore_poison().push(Recorded::Subtree(
            path.to_owned(),
            scan.file_count,
            scan.total_bytes,
            scan.top_level_is_directory,
        ));
    }
}
