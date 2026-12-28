//! Tests for following a file that changes under a session: tail mode, reloading, and the watcher.

use super::session;
use super::session_store::BackendType;
use super::session_test_support::{
    GATE_TIMEOUT, append_test_file, create_test_dir, upgraded_to_line_index, wait_for_watcher_subscribed,
    write_test_file,
};
use super::{FULL_LOAD_THRESHOLD, ViewerError};
use crate::session_test_support::viewer;
use cmdr_fs::testing::{app_path_of_native, wait_until};
use cmdr_fs::volume::root_volume_id;
use std::fs;
use std::sync::atomic::AtomicBool;
use std::thread;
use std::time::Duration;

// ─── Tail mode + reload + watcher wiring ─────────────────

#[test]
fn tail_mode_toggle_persists_on_session() {
    let dir = create_test_dir("tail_toggle");
    let file = write_test_file(&dir, "log.txt", "hello\n");
    let result = viewer()
        .open_session(&app_path_of_native(&file), &root_volume_id())
        .unwrap();
    let sid = result.session_id.clone();

    assert!(!viewer().test_only_tail_mode(&sid));
    viewer().set_tail_mode(&sid, true).unwrap();
    assert!(viewer().test_only_tail_mode(&sid));
    viewer().set_tail_mode(&sid, false).unwrap();
    assert!(!viewer().test_only_tail_mode(&sid));

    viewer().close_session(&sid).unwrap();
}

#[test]
fn reload_replaces_backend_against_current_disk_contents() {
    let dir = create_test_dir("reload");
    let file = write_test_file(&dir, "log.txt", "first\n");
    let result = viewer()
        .open_session(&app_path_of_native(&file), &root_volume_id())
        .unwrap();
    let sid = result.session_id.clone();

    // Overwrite the file out of band: same path, fully replaced content.
    fs::write(&file, "first\nsecond\nthird\n").unwrap();

    viewer().reload(&sid).unwrap();
    let status = viewer().get_session_status(&sid).unwrap();
    assert!(status.total_lines.is_some());
    let chunk = viewer()
        .get_lines(&sid, super::SeekTarget::Row(1), 2, &AtomicBool::new(false))
        .unwrap();
    assert_eq!(chunk.texts(), vec!["second", "third"]);

    viewer().close_session(&sid).unwrap();
}

/// The reload toast words a deleted file apart from a slow disk or a refused read,
/// so the kind must survive to the frontend (#153).
#[test]
fn reload_of_a_deleted_file_answers_not_found() {
    let dir = create_test_dir("reload_deleted");
    let file = write_test_file(&dir, "log.txt", "first\n");
    let result = viewer()
        .open_session(&app_path_of_native(&file), &root_volume_id())
        .unwrap();
    let sid = result.session_id.clone();

    fs::remove_file(&file).unwrap();

    let err = viewer().reload(&sid).unwrap_err();
    assert!(matches!(err, ViewerError::NotFound { .. }), "got {err:?}");

    viewer().close_session(&sid).unwrap();
}

#[test]
fn set_tail_mode_enabling_catches_up_existing_growth() {
    let dir = create_test_dir("tail_catchup");
    // Use a file just over FULL_LOAD_THRESHOLD so we land on ByteSeek and
    // then upgrade to LineIndex. We use ByteSeek's extend_to which simply
    // updates total_bytes; the catch-up check still proves the path is wired.
    let initial: String = "a\n".repeat((FULL_LOAD_THRESHOLD as usize / 2) + 1);
    let file = write_test_file(&dir, "log.txt", &initial);
    let result = viewer()
        .open_session(&app_path_of_native(&file), &root_volume_id())
        .unwrap();
    let sid = result.session_id.clone();
    let original_bytes = result.total_bytes;

    // Grow on disk while tail is off.
    {
        use std::io::Write;
        let mut f = fs::OpenOptions::new().append(true).open(&file).unwrap();
        f.write_all(b"extra-bytes-extra-bytes-extra-bytes-\n").unwrap();
    }
    let on_disk = fs::metadata(&file).unwrap().len();
    assert!(on_disk > original_bytes);

    viewer().set_tail_mode(&sid, true).unwrap();

    // The catch-up runs in the background; the backend's total_bytes snaps to
    // the on-disk size once it lands (ByteSeek's extend_to updates the size
    // field; LineIndex re-indexes through the same path).
    wait_until(
        Duration::from_secs(3),
        "the tail catch-up to reach the on-disk size",
        || {
            viewer()
                .get_lines(&sid, super::SeekTarget::Fraction(0.99), 2, &AtomicBool::new(false))
                .expect("get lines")
                .total_bytes
                >= on_disk
        },
    );

    viewer().close_session(&sid).unwrap();
}

// Regression (#153): the catch-up stat ran inline, so on a stalled network mount the
// command hit its 2 s timeout, the switch flipped back off, and the backend stayed in
// tail mode. The flag must land and the call return whatever the stat does.
#[test]
fn set_tail_mode_returns_while_the_catch_up_check_is_still_waiting_on_the_file() {
    let dir = create_test_dir("tail_catchup_stalled");
    let file = write_test_file(&dir, "log.txt", "hello\n");
    let result = viewer()
        .open_session(&app_path_of_native(&file), &root_volume_id())
        .unwrap();
    let sid = result.session_id.clone();

    session::test_gate::TAIL_CATCH_UP.arm();
    let (done_tx, done_rx) = std::sync::mpsc::channel();
    let sid_for_call = sid.clone();
    thread::spawn(move || {
        let _ = done_tx.send(viewer().set_tail_mode(&sid_for_call, true));
    });

    session::test_gate::TAIL_CATCH_UP.wait_until_reached(Duration::from_secs(3));
    let returned = done_rx.recv_timeout(Duration::from_secs(2));
    // Let the parked catch-up finish before asserting, so a failure doesn't strand it.
    session::test_gate::TAIL_CATCH_UP.release();

    assert!(
        matches!(returned, Ok(Ok(()))),
        "set_tail_mode should return while the stat is parked, got {returned:?}"
    );
    assert!(viewer().test_only_tail_mode(&sid));

    viewer().close_session(&sid).unwrap();
}

#[test]
fn tail_mode_on_extends_backend_when_watcher_reports_grew() {
    // Integration-style test for the watcher → session pipeline. We exercise
    // the full handler stack (handle_watcher_event → apply_tail_extend →
    // backend.extend_to_boxed → ArcSwap::store), but inject the WatcherEvent
    // directly via the watcher's test-only hook instead of waiting on the
    // macOS FSEvents debouncer. Reasons: (1) FSEvents latency is variable
    // (~1–3 s) and the 8 s nextest cap leaves no margin for a real-FS test
    // to also wait for the background ByteSeek → LineIndex upgrade; (2) the
    // watcher's own tests already cover the FS-event path end-to-end against
    // tempfile.
    let dir = create_test_dir("tail_int");
    let line = "x".repeat(120) + "\n";
    let line_count = (FULL_LOAD_THRESHOLD as usize / line.len()) + 100;
    let initial: String = line.repeat(line_count);
    let path = write_test_file(&dir, "tail-int.log", &initial);

    let result = viewer()
        .open_session(&app_path_of_native(&path), &root_volume_id())
        .unwrap();
    let sid = result.session_id.clone();
    let original_bytes = result.total_bytes;
    // Sync on the background subscribe before mutating, so the catch-up re-stat
    // stays a no-op and the explicit emit below is the driver under test.
    wait_for_watcher_subscribed();

    // Wait for the background ByteSeek → LineIndex upgrade to finish so
    // we're testing the post-upgrade fast path (extend an existing
    // LineIndex), not the upgrade-queue interaction (already covered by
    // `test_append_during_upgrade_not_dropped`).
    wait_until(Duration::from_secs(3), "the upgrade thread to complete", || {
        upgraded_to_line_index(&sid)
    });

    // Switch on tail mode now (before the watcher fires).
    viewer().set_tail_mode(&sid, true).unwrap();

    // Append to disk first so extend_to has something to scan.
    {
        use std::io::Write;
        let mut f = fs::OpenOptions::new().append(true).open(&path).unwrap();
        f.write_all(b"second line at the end\n").unwrap();
    }
    let want_size = fs::metadata(&path).unwrap().len();
    assert!(want_size > original_bytes);

    // Drive the watcher → session handler directly via the test-only emit
    // hook on the watcher singleton, then poll until apply_tail_extend has
    // moved the backend's view forward.
    let sent = super::watcher::test_only_emit(
        &fs::canonicalize(&path).unwrap(),
        super::watcher::WatcherEvent::Grew(want_size),
    );
    assert!(sent > 0, "test_only_emit should have found a subscriber");

    let description = format!("the tail-mode handler to extend the backend to a total of {want_size}");
    wait_until(Duration::from_secs(3), &description, || {
        viewer()
            .get_lines(&sid, super::SeekTarget::Fraction(0.0), 1, &AtomicBool::new(false))
            .expect("get lines")
            .total_bytes
            >= want_size
    });

    viewer().close_session(&sid).unwrap();
}

#[test]
fn tail_mode_on_a_full_load_file_reopens_it_to_take_in_the_append() {
    // FullLoad can't extend in place, so a small file (a fresh `cmdr.log`) must
    // reopen on growth; without that, tail mode does nothing below 1 MB.
    let dir = create_test_dir("tail_full_load");
    let path = write_test_file(&dir, "small.log", "first line\nsecond line\n");

    let result = viewer()
        .open_session(&app_path_of_native(&path), &root_volume_id())
        .unwrap();
    let sid = result.session_id.clone();
    assert!(matches!(result.backend_type, BackendType::FullLoad));
    wait_for_watcher_subscribed();
    viewer().set_tail_mode(&sid, true).unwrap();

    {
        use std::io::Write;
        let mut f = fs::OpenOptions::new().append(true).open(&path).unwrap();
        f.write_all(b"appended while tailing\n").unwrap();
    }
    let want_size = fs::metadata(&path).unwrap().len();
    let sent = super::watcher::test_only_emit(
        &fs::canonicalize(&path).unwrap(),
        super::watcher::WatcherEvent::Grew(want_size),
    );
    assert!(sent > 0, "test_only_emit should have found a subscriber");

    wait_until(
        Duration::from_secs(3),
        "the tail-mode handler to reopen the FullLoad file",
        || {
            viewer()
                .get_lines(&sid, super::SeekTarget::Row(2), 1, &AtomicBool::new(false))
                .expect("get lines")
                .texts()
                == vec!["appended while tailing"]
        },
    );

    viewer().close_session(&sid).unwrap();
}

// ─── Audit fix coverage ────────────────────────────────────────────────────────────

#[test]
fn test_tail_extend_during_encoding_rebuild_discards_stale_extend() {
    // The round-3 audit caught: `apply_tail_extend` snapshots the backend, runs
    // a multi-second `extend_to_boxed`, then stores. If an encoding rebuild
    // installs a new backend during the extend, the tail's store would clobber
    // it. The fix uses `Arc::ptr_eq` between the snapshot and the live backend
    // before storing; on mismatch, the extend is discarded and the EOF is
    // re-queued.
    //
    // We script the timing with `test_only_run_tail_extend_with_swap`: it
    // snapshots, runs a `swap_callback` (we use it to call `reload`, which
    // installs a brand-new backend), then runs `extend_to_boxed`, then runs
    // the same ptr-eq check the production code uses. Returns `false` if the
    // stale extend was discarded — that's the assertion.
    let dir = create_test_dir("tail_clobber_race");
    let initial: String = "x\n".repeat((FULL_LOAD_THRESHOLD as usize / 2) + 1);
    let file = write_test_file(&dir, "race.log", &initial);
    let result = viewer()
        .open_session(&app_path_of_native(&file), &root_volume_id())
        .unwrap();
    let sid = result.session_id.clone();

    // Grow the file so apply_tail_extend has something to extend to.
    {
        use std::io::Write;
        let mut f = fs::OpenOptions::new().append(true).open(&file).unwrap();
        f.write_all(b"appended\n").unwrap();
    }
    let new_size = fs::metadata(&file).unwrap().len();

    let sid_for_swap = sid.clone();
    let stored = viewer().test_only_run_tail_extend_with_swap(&sid, new_size, move || {
        // While the watcher's extend is in flight, a "rebuild" installs a
        // brand-new backend via reload(). The tail's stale extend must NOT
        // clobber it.
        viewer().reload(&sid_for_swap).unwrap();
    });
    assert!(
        !stored,
        "stale extend must be discarded after a swap installs a fresh backend"
    );

    // The EOF should be re-queued so a follow-up FS event still catches up.
    let queued = viewer().test_only_pending_grew(&sid);
    assert!(
        matches!(queued, Some(eof) if eof >= new_size),
        "discarded extend must re-queue the EOF; got {:?}",
        queued
    );

    viewer().close_session(&sid).unwrap();
}

#[test]
fn test_append_during_upgrade_not_dropped() {
    // A watcher Grew event arriving while the ByteSeek -> LineIndex upgrade is
    // mid-scan queues into `pending_grew`. The upgrade thread's drain-and-swap
    // critical section reads-and-clears the queue and extends the new
    // LineIndex to the queued EOF. So the final backend covers the full file,
    // not just the pre-upgrade EOF.
    //
    // We script timing with the `UPGRADE_PRE_DRAIN` gate: the upgrade thread
    // parks with its scan already finished, so the append we make while it's
    // held is invisible to the fresh LineIndex. The only way it can reach the
    // final backend is the drain picking our queued EOF up and extending.
    let dir = create_test_dir("append_during_upgrade");
    session::test_gate::UPGRADE_PRE_DRAIN.arm();

    // ~2 MB file -> ByteSeek + upgrade.
    let line = "x".repeat(80) + "\n";
    let line_count = (2 * FULL_LOAD_THRESHOLD as usize) / line.len();
    let content = line.repeat(line_count);
    let file = write_test_file(&dir, "upgrade.log", &content);
    let original_size = fs::metadata(&file).unwrap().len();

    let result = viewer()
        .open_session(&app_path_of_native(&file), &root_volume_id())
        .unwrap();
    let sid = result.session_id.clone();

    // Block until the upgrade thread is parked with its scan complete.
    session::test_gate::UPGRADE_PRE_DRAIN.wait_until_reached(GATE_TIMEOUT);

    // Append 500 KB. The scanned backend can't know about these bytes.
    let suffix: String = ("y".repeat(80) + "\n").repeat(6400);
    let new_size = append_test_file(&file, &suffix);
    assert!(new_size > original_size);

    // Queue the EOF the way the real watcher would, then let the swap run.
    viewer().test_only_push_pending_grew(&sid, new_size);
    session::test_gate::UPGRADE_PRE_DRAIN.release();

    wait_until(Duration::from_secs(15), "the upgrade thread to drain and swap", || {
        upgraded_to_line_index(&sid)
    });

    let chunk = viewer()
        .get_lines(&sid, super::SeekTarget::Fraction(0.0), 1, &AtomicBool::new(false))
        .unwrap();
    assert_eq!(
        chunk.total_bytes, new_size,
        "upgrade drain must absorb the queued append"
    );
    assert!(
        chunk.total_rows.is_exact() && chunk.total_rows.rows() > line_count,
        "total_rows must cover the appended block; got {:?}",
        chunk.total_rows,
    );

    viewer().close_session(&sid).unwrap();
}

#[test]
fn test_append_between_drain_and_swap_not_dropped() {
    // Variant where multiple appends queue during the upgrade. Two watcher
    // events must coalesce to the later EOF, and the drain must land on that
    // one. Same `UPGRADE_PRE_DRAIN` gate: both appends happen after the scan,
    // so only the drain can carry them onto the final backend.
    let dir = create_test_dir("append_between_drain_swap");
    session::test_gate::UPGRADE_PRE_DRAIN.arm();

    let line = "z".repeat(80) + "\n";
    let line_count = (FULL_LOAD_THRESHOLD as usize / line.len()) + 1000;
    let content = line.repeat(line_count);
    let file = write_test_file(&dir, "race.log", &content);

    let result = viewer()
        .open_session(&app_path_of_native(&file), &root_volume_id())
        .unwrap();
    let sid = result.session_id.clone();

    // Hold the upgrade at the gate so both EOFs are provably queued after the
    // scan and before the swap.
    session::test_gate::UPGRADE_PRE_DRAIN.wait_until_reached(GATE_TIMEOUT);

    // Two consecutive queued EOFs: simulates two watcher events the
    // production code must coalesce into the final one.
    let mid_size = append_test_file(&file, "first-append\n");
    viewer().test_only_push_pending_grew(&sid, mid_size);

    let final_size = append_test_file(&file, "second-append-bigger\n");
    viewer().test_only_push_pending_grew(&sid, final_size);

    // The queue must still be intact and coalesced to the later EOF: nothing
    // may have drained it while we were setting up.
    assert_eq!(
        viewer().test_only_pending_grew(&sid),
        Some(final_size),
        "both EOFs must still be queued, coalesced, when the swap is released"
    );
    session::test_gate::UPGRADE_PRE_DRAIN.release();

    wait_until(Duration::from_secs(15), "the upgrade thread to drain and swap", || {
        upgraded_to_line_index(&sid)
    });

    let chunk = viewer()
        .get_lines(&sid, super::SeekTarget::Fraction(0.0), 1, &AtomicBool::new(false))
        .unwrap();
    assert_eq!(
        chunk.total_bytes, final_size,
        "coalesced queue must land on the final backend"
    );

    viewer().close_session(&sid).unwrap();
}

#[test]
fn test_session_emits_file_changed_on_append() {
    // We can't easily intercept Tauri events from a unit test without an
    // AppHandle, so we verify the observable side of the same code path: an
    // append with tail-on flips through `apply_tail_extend` and advances
    // total_bytes on the active backend. We use a > 1 MB file so the
    // backend is ByteSeek (or LineIndex after upgrade), both of which
    // support `extend_to_boxed`. FullLoad declines extension and would only
    // surface via the FE reload toast.
    let dir = create_test_dir("emit_on_append");
    let line = "a\n";
    let line_count = (FULL_LOAD_THRESHOLD as usize / line.len()) + 100;
    let initial: String = line.repeat(line_count);
    let file = write_test_file(&dir, "emit.log", &initial);
    let result = viewer()
        .open_session(&app_path_of_native(&file), &root_volume_id())
        .unwrap();
    let sid = result.session_id.clone();
    // Sync on the background subscribe before mutating the file, so the
    // catch-up re-stat stays a no-op and the explicit emit below is the driver.
    wait_for_watcher_subscribed();
    viewer().set_tail_mode(&sid, true).unwrap();

    let new_size = append_test_file(&file, "extra-line-content\n");

    let canonical = fs::canonicalize(&file).unwrap();
    let sent = super::watcher::test_only_emit(&canonical, super::watcher::WatcherEvent::Grew(new_size));
    assert!(sent > 0, "test_only_emit must reach the session's subscriber");

    let total_bytes = || {
        viewer()
            .get_lines(&sid, super::SeekTarget::Fraction(0.0), 1, &AtomicBool::new(false))
            .expect("get lines")
            .total_bytes
    };
    wait_until(
        Duration::from_secs(8),
        "the tail-on watcher event to advance backend total_bytes",
        || total_bytes() >= new_size,
    );
    assert_eq!(
        total_bytes(),
        new_size,
        "tail-on watcher event must advance backend total_bytes to exactly the new size"
    );

    viewer().close_session(&sid).unwrap();
}

#[test]
fn test_session_tail_mode_off_does_not_extend_index() {
    // With tail mode OFF: a Grew event must NOT change total_lines on the
    // active backend. The FE still gets the `viewer:file-changed` event and
    // renders its reload toast; only `reload()` actually re-indexes.
    let dir = create_test_dir("tail_off_no_extend");
    let initial = "a\nb\nc\n";
    let file = write_test_file(&dir, "tailoff.log", initial);
    let result = viewer()
        .open_session(&app_path_of_native(&file), &root_volume_id())
        .unwrap();
    let sid = result.session_id.clone();
    wait_for_watcher_subscribed();
    assert!(!viewer().test_only_tail_mode(&sid));

    let original_lines = viewer().get_session_status(&sid).unwrap().total_lines;

    let new_size = append_test_file(&file, "d\ne\nf\n");

    let canonical = fs::canonicalize(&file).unwrap();
    super::watcher::test_only_emit(&canonical, super::watcher::WatcherEvent::Grew(new_size));

    // allowed-test-sleep: negative assertion. With tail mode off the manager's only reaction to a
    // Grew event is a Tauri emit, which no test can observe, so there is nothing to wait on; the
    // window is what gives "total_lines never moved" its meaning
    thread::sleep(Duration::from_millis(400));
    let after_lines = viewer().get_session_status(&sid).unwrap().total_lines;
    assert_eq!(
        original_lines, after_lines,
        "tail-off watcher events must not extend the line index"
    );

    // After explicit reload, the backend reflects the new content.
    viewer().reload(&sid).unwrap();
    let reloaded_lines = viewer().get_session_status(&sid).unwrap().total_lines;
    assert!(
        reloaded_lines.unwrap_or(0) > after_lines.unwrap_or(0),
        "reload must surface the new content"
    );

    viewer().close_session(&sid).unwrap();
}

#[test]
fn test_session_rotation_reopens_backend() {
    // A `Replaced` event triggers an internal reload, which installs a fresh
    // backend. Observable via total_bytes: post-rotation it matches the new
    // file size.
    let dir = create_test_dir("rotation");
    fs::write(dir.join("rot.log"), b"old content\n").unwrap();
    let file = dir.join("rot.log");
    let result = viewer()
        .open_session(&app_path_of_native(&file), &root_volume_id())
        .unwrap();
    let sid = result.session_id.clone();
    let original_bytes = result.total_bytes;
    wait_for_watcher_subscribed();

    // Replace the file with a longer one.
    let new_path = dir.join("rot.log.new");
    fs::write(&new_path, b"NEW: longer content goes here\n").unwrap();
    fs::rename(&new_path, &file).unwrap();
    let new_size = fs::metadata(&file).unwrap().len();
    assert!(new_size != original_bytes);

    // Drive the rotation via the watcher's test-only emit hook.
    let canonical = fs::canonicalize(&file).unwrap();
    super::watcher::test_only_emit(&canonical, super::watcher::WatcherEvent::Replaced);

    wait_until(
        Duration::from_secs(3),
        "the rotation to reopen against the new bytes",
        || {
            viewer()
                .get_lines(&sid, super::SeekTarget::Fraction(0.0), 1, &AtomicBool::new(false))
                .expect("get lines")
                .total_bytes
                == new_size
        },
    );

    viewer().close_session(&sid).unwrap();
}

#[test]
fn test_session_close_stops_watcher() {
    // `close_session` flips `watcher_stop`; the manager thread observes it on
    // its next 200 ms poll cycle and exits, dropping the
    // `ViewerSubscription`. The subscription's `Drop` unregisters the path
    // from the shared singleton.
    let dir = create_test_dir("close_stops_watcher");
    let file = write_test_file(&dir, "tmp.log", "hi\n");
    let result = viewer()
        .open_session(&app_path_of_native(&file), &root_volume_id())
        .unwrap();
    let sid = result.session_id.clone();

    wait_for_watcher_subscribed();
    let canonical = fs::canonicalize(&file).unwrap();
    // The subscription is alive: a test-only emit reaches it.
    let sent_before = super::watcher::test_only_emit(&canonical, super::watcher::WatcherEvent::MetadataOnly);
    assert!(sent_before > 0, "manager thread should be subscribed before close");

    viewer().close_session(&sid).unwrap();

    // Give the manager thread ~300 ms to observe `watcher_stop` and drop its
    // subscription. After that, no subscribers should remain for the path.
    wait_until(
        Duration::from_secs(2),
        "close_session to drop the watcher subscription",
        || super::watcher::test_only_emit(&canonical, super::watcher::WatcherEvent::MetadataOnly) == 0,
    );
}

/// Swaps the open file for another one, the way an atomic save or a log rotation does.
fn replace_file(path: &std::path::Path, content: &str) {
    let staged = path.with_extension("new");
    fs::write(&staged, content).unwrap();
    fs::rename(&staged, path).unwrap();
}

fn first_row(sid: &str) -> String {
    viewer()
        .get_lines(sid, super::SeekTarget::Row(0), 1, &AtomicBool::new(false))
        .unwrap()
        .texts()[0]
        .to_string()
}

/// The upgrade reads the file that was open when it started. A reload that lands first
/// (the file was replaced) keeps showing the new file once that scan finishes.
#[test]
fn a_file_replaced_while_it_was_indexing_keeps_showing_its_new_content() {
    let dir = create_test_dir("reload_during_upgrade");
    let file = write_test_file(&dir, "log.txt", &"old\n".repeat(FULL_LOAD_THRESHOLD as usize / 4 + 500));
    let exits_before = session::test_gate::upgrade_exit_count();
    session::test_gate::UPGRADE_PRE_DRAIN.arm();
    let sid = viewer()
        .open_session(&app_path_of_native(&file), &root_volume_id())
        .unwrap()
        .session_id;
    session::test_gate::UPGRADE_PRE_DRAIN.wait_until_reached(GATE_TIMEOUT);

    replace_file(&file, "new\n");
    viewer().reload(&sid).unwrap();
    session::test_gate::UPGRADE_PRE_DRAIN.release();
    wait_until(Duration::from_secs(5), "the upgrade to exit", || {
        session::test_gate::upgrade_exit_count() > exits_before
    });

    assert_eq!(first_row(&sid), "new");
    let status = viewer().get_session_status(&sid).unwrap();
    assert!(matches!(status.backend_type, BackendType::FullLoad), "got {status:?}");
    assert!(!status.is_indexing);
    viewer().close_session(&sid).unwrap();
}

/// The same for the scan an encoding switch started.
#[test]
fn a_file_replaced_during_an_encoding_rebuild_keeps_showing_its_new_content() {
    let dir = create_test_dir("reload_during_rebuild");
    let file = write_test_file(&dir, "log.txt", &"old\n".repeat(FULL_LOAD_THRESHOLD as usize / 4 + 500));
    let sid = viewer()
        .open_session(&app_path_of_native(&file), &root_volume_id())
        .unwrap()
        .session_id;
    wait_until(Duration::from_secs(5), "the initial upgrade", || {
        upgraded_to_line_index(&sid)
    });
    let exits_before = session::test_gate::rebuild_exit_count();
    session::test_gate::REBUILD_PRE_DRAIN.arm();
    viewer().set_encoding(&sid, super::FileEncoding::Utf8WithBom).unwrap();
    session::test_gate::REBUILD_PRE_DRAIN.wait_until_reached(GATE_TIMEOUT);

    replace_file(&file, "new\n");
    viewer().reload(&sid).unwrap();
    session::test_gate::REBUILD_PRE_DRAIN.release();
    wait_until(Duration::from_secs(5), "the rebuild to exit", || {
        session::test_gate::rebuild_exit_count() > exits_before
    });

    assert_eq!(first_row(&sid), "new");
    assert!(!viewer().get_session_status(&sid).unwrap().is_indexing);
    viewer().close_session(&sid).unwrap();
}

/// A size queued before the scan took in more of the file is old news: the fresh index keeps
/// every row it found.
#[test]
fn a_queued_size_below_what_the_scan_covered_cuts_nothing_off() {
    let dir = create_test_dir("stale_pending");
    let file = write_test_file(
        &dir,
        "log.txt",
        &"line\n".repeat(FULL_LOAD_THRESHOLD as usize / 5 + 500),
    );
    session::test_gate::UPGRADE_PRE_DRAIN.arm();
    let opened = viewer()
        .open_session(&app_path_of_native(&file), &root_volume_id())
        .unwrap();
    let sid = opened.session_id;
    let total_after = |what: &str| {
        wait_until(Duration::from_secs(5), what, || upgraded_to_line_index(&sid));
        viewer()
            .get_lines(&sid, super::SeekTarget::Row(0), 1, &AtomicBool::new(false))
            .unwrap()
            .total_bytes
    };

    session::test_gate::UPGRADE_PRE_DRAIN.wait_until_reached(GATE_TIMEOUT);
    viewer().test_only_push_pending_grew(&sid, opened.total_bytes - 100);
    session::test_gate::UPGRADE_PRE_DRAIN.release();
    assert_eq!(total_after("the upgrade"), opened.total_bytes);

    session::test_gate::REBUILD_PRE_DRAIN.arm();
    viewer().set_encoding(&sid, super::FileEncoding::Utf8WithBom).unwrap();
    session::test_gate::REBUILD_PRE_DRAIN.wait_until_reached(GATE_TIMEOUT);
    viewer().test_only_push_pending_grew(&sid, opened.total_bytes - 100);
    session::test_gate::REBUILD_PRE_DRAIN.release();
    assert_eq!(total_after("the rebuild"), opened.total_bytes);

    viewer().close_session(&sid).unwrap();
}

/// The open's indexing timer fires whether or not the index is long done. A rebuild running
/// by then keeps the growth queued for it.
#[test]
fn the_indexing_timeout_leaves_a_later_rebuilds_queued_growth_alone() {
    let dir = create_test_dir("timeout_during_rebuild");
    let file = write_test_file(
        &dir,
        "log.txt",
        &"line\n".repeat(FULL_LOAD_THRESHOLD as usize / 5 + 500),
    );
    let sid = viewer()
        .open_session(&app_path_of_native(&file), &root_volume_id())
        .unwrap()
        .session_id;
    wait_until(Duration::from_secs(5), "the initial upgrade", || {
        upgraded_to_line_index(&sid)
    });
    session::test_gate::REBUILD_PRE_DRAIN.arm();
    viewer().set_encoding(&sid, super::FileEncoding::Utf8WithBom).unwrap();
    session::test_gate::REBUILD_PRE_DRAIN.wait_until_reached(GATE_TIMEOUT);
    let grown = append_test_file(&file, "more\n");
    viewer().test_only_push_pending_grew(&sid, grown);

    viewer().give_up_on_index(&sid);
    let queued = viewer().test_only_pending_grew(&sid);
    session::test_gate::REBUILD_PRE_DRAIN.release();

    assert_eq!(queued, Some(grown));
    viewer().close_session(&sid).unwrap();
}

/// An index that takes too long is given up: the session says it's done indexing, stays on
/// ByteSeek, and the scan stores nothing when it does finish.
#[test]
fn an_index_given_up_on_never_lands() {
    let dir = create_test_dir("index_given_up");
    let file = write_test_file(
        &dir,
        "log.txt",
        &"line\n".repeat(FULL_LOAD_THRESHOLD as usize / 5 + 500),
    );
    let exits_before = session::test_gate::upgrade_exit_count();
    session::test_gate::UPGRADE_PRE_DRAIN.arm();
    let sid = viewer()
        .open_session(&app_path_of_native(&file), &root_volume_id())
        .unwrap()
        .session_id;
    session::test_gate::UPGRADE_PRE_DRAIN.wait_until_reached(GATE_TIMEOUT);
    assert!(viewer().get_session_status(&sid).unwrap().is_indexing);

    viewer().give_up_on_index(&sid);
    assert!(!viewer().get_session_status(&sid).unwrap().is_indexing);
    session::test_gate::UPGRADE_PRE_DRAIN.release();
    wait_until(Duration::from_secs(5), "the upgrade to exit", || {
        session::test_gate::upgrade_exit_count() > exits_before
    });

    let status = viewer().get_session_status(&sid).unwrap();
    assert!(matches!(status.backend_type, BackendType::ByteSeek), "got {status:?}");
    viewer().close_session(&sid).unwrap();
}
