//! Pipes, sockets, and devices: a copy leaves them out and says so.

use std::fs;

use super::*;
use crate::event_sinks::CollectorEventSink;
use crate::testing::TestOperations;

/// ❗ A pipe or a socket has nothing to copy, and the copy says it stayed: a script that deletes the source
/// after a clean copy would take it along.
#[test]
fn a_special_file_is_a_counted_skip_wherever_it_sits() {
    let engine = TestOperations::new();
    let tmp = tempfile::tempdir().expect("tempdir");
    let (folder, dst) = (tmp.path().join("src"), tmp.path().join("dst"));
    fs::create_dir_all(&folder).unwrap();
    fs::create_dir_all(&dst).unwrap();
    fs::write(folder.join("file.txt"), "x").unwrap();
    let pipes = [folder.join("inside"), tmp.path().join("picked")];
    for pipe in &pipes {
        let name = std::ffi::CString::new(pipe.to_str().expect("UTF-8")).expect("no NUL");
        // SAFETY: `name` is a NUL-terminated path that outlives the call.
        assert_eq!(unsafe { libc::mkfifo(name.as_ptr(), 0o600) }, 0);
    }

    let events = Arc::new(CollectorEventSink::new());
    let state = Arc::new(engine.new_operation_state(Duration::from_millis(200)));
    copy_files_with_progress_inner(
        &*events,
        &OperationId::from_wire("op-special-files"),
        &state,
        &[folder, pipes[1].clone()],
        &dst,
        &WriteOperationConfig::default(),
    )
    .expect("the rest is copied");

    let complete = events.complete.lock().unwrap();
    assert_eq!(complete[0].files_skipped, 2);
    let left_out = state.skips.snapshot();
    let left_out: Vec<_> = (left_out.items.iter())
        .map(|item| (item.path.as_str(), &item.reason))
        .collect();
    let named = pipes
        .each_ref()
        .map(|pipe| (pipe.to_str().expect("UTF-8"), &crate::types::SkipCause::SpecialFile));
    assert_eq!(left_out, named);
}
