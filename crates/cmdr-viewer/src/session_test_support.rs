//! Fixture helpers the session test files share.

use std::fs;
use std::path::{Path, PathBuf};
use std::time::Duration;

use super::SearchMode;
use super::session_store::BackendType;
use cmdr_fs::testing::{TestDir, wait_until};

/// The viewer the tests open sessions on (`testing.rs`).
pub(crate) fn viewer() -> &'static super::Viewer {
    crate::testing::test_viewer()
}

pub(super) fn create_test_dir(name: &str) -> TestDir {
    TestDir::new(&format!("viewer_session_{}", name))
}

pub(super) fn write_test_file(dir: &Path, name: &str, content: &str) -> PathBuf {
    let file = dir.join(name);
    fs::write(&file, content).unwrap();
    file
}

/// Default mode for existing tests: literal, case-sensitive (matches pre-mode behaviour
/// for ASCII queries). Tests that exercise case-insensitivity should pass an explicit
/// `SearchMode { case_sensitive: false, .. }`.
pub(super) fn literal_mode() -> SearchMode {
    SearchMode {
        use_regex: false,
        case_sensitive: true,
    }
}

/// How long a test waits for a background worker to park at its gate. Generous
/// on purpose: it's a stuck-thread backstop, not a timing assumption, so a
/// loaded CI runner never trips it. Blowing it means the worker never spawned.
pub(super) const GATE_TIMEOUT: Duration = Duration::from_secs(30);

/// Append to a file the way a real tail-mode writer does, and return the new size.
///
/// Use this, never `fs::write` with the whole grown content, for any write to a
/// file that an open session is watching. `fs::write` is `File::create`
/// (`O_TRUNC`) + `write_all`, so it drops the file to 0 bytes mid-call. A
/// background upgrade or rebuild scan that lands in that window indexes an
/// empty file and swaps in a 0-byte backend, and the real watcher would see a
/// spurious `Shrunk`. Appending only ever grows the file, so neither can happen
/// whatever the scheduler does.
pub(super) fn append_test_file(file: &Path, extra: &str) -> u64 {
    use std::io::Write;
    let mut handle = fs::OpenOptions::new()
        .append(true)
        .open(file)
        .expect("test file must exist to append to");
    handle.write_all(extra.as_bytes()).expect("append must succeed");
    handle.flush().expect("append flush must succeed");
    fs::metadata(file).expect("appended file must stat").len()
}

/// Wait until a freshly-opened session's watcher subscribe has landed, so
/// `test_only_emit` reliably reaches a subscriber. The subscribe runs on a
/// background thread off `open_session`'s critical path (see
/// `spawn_watcher_manager`), so tests that inject synthetic watcher events must
/// sync on it instead of assuming the watcher is live the moment open returns.
/// Each test runs in its own nextest process, so `watch_count() > 0` reflects
/// only the session(s) opened in this test.
pub(super) fn wait_for_watcher_subscribed() {
    wait_until(Duration::from_secs(2), "the watcher subscribe to land", || {
        super::watcher::VIEWER_WATCHER_MANAGER.watch_count() > 0
    });
}

/// Whether the background ByteSeek → LineIndex upgrade (or an encoding rebuild) has settled.
pub(super) fn upgraded_to_line_index(sid: &str) -> bool {
    let status = viewer().get_session_status(sid).expect("session status");
    matches!(status.backend_type, BackendType::LineIndex) && !status.is_indexing
}
