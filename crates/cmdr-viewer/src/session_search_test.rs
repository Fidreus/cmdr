//! Tests for searching a session: delivery, canceling, the watchdog, and invalid queries.

use super::session;
use super::session_store::SearchStatus;
use super::session_test_support::{create_test_dir, literal_mode, write_test_file};
use super::{MAX_SEARCH_MATCHES, SearchMode};
use crate::session_test_support::viewer;
use cmdr_fs::testing::{app_path_of_native, wait_until};
use cmdr_fs::volume::root_volume_id;
use std::thread;
use std::time::Duration;

#[test]
fn search_start_and_poll() {
    let dir = create_test_dir("search");
    let file = write_test_file(&dir, "test.txt", "hello world\nfoo bar\nhello again\n");

    let open_result = viewer()
        .open_session(&app_path_of_native(&file), &root_volume_id())
        .unwrap();
    let sid = &open_result.session_id;

    // Start search
    viewer().search_start(sid, "hello".to_string(), literal_mode()).unwrap();

    wait_until(Duration::from_secs(1), "the search to complete", || {
        let poll = viewer().search_poll(sid, 0).expect("search poll");
        if !matches!(poll.status, SearchStatus::Done) {
            return false;
        }
        assert_eq!(poll.new_matches.len(), 2);
        assert_eq!(poll.total_match_count, 2);
        true
    });

    viewer().close_session(sid).unwrap();
}

/// Starts a search for `query` and cancels it while it's sure to be running, held before its scan.
/// ❌ Not "cancel right after the start": even a big file searches in milliseconds, and a loaded
/// machine kept the test's thread off the CPU (or behind the upgrade's `SESSIONS` lock) that long,
/// so the search sometimes ended `Done` first, for good.
///
/// The cancel flag is set synchronously; the search thread sees it on its next iteration and exits,
/// writing the final `SearchStatus::Cancelled` to the shared status mutex.
fn cancel_a_running_search(sid: &str, query: &str) {
    session::test_gate::SEARCH_PRE_SCAN.arm();
    viewer().search_start(sid, query.to_string(), literal_mode()).unwrap();
    session::test_gate::SEARCH_PRE_SCAN.wait_until_reached(Duration::from_secs(5));
    viewer().search_cancel(sid).unwrap();
    session::test_gate::SEARCH_PRE_SCAN.release();
}

#[test]
fn search_cancel_works() {
    let dir = create_test_dir("search_cancel");
    let content = "hello world\n".repeat(100000);
    let file = write_test_file(&dir, "test.txt", &content);

    let open_result = viewer()
        .open_session(&app_path_of_native(&file), &root_volume_id())
        .unwrap();
    let sid = &open_result.session_id;

    cancel_a_running_search(sid, "hello");

    // Wait for the thread to observe the cancel and transition to Cancelled.
    // We accept Running (thread still in flight) along the way.
    wait_until(Duration::from_secs(2), "the search to transition to Cancelled", || {
        let poll = viewer().search_poll(sid, 0).expect("search poll");
        if matches!(poll.status, SearchStatus::Cancelled) {
            return true;
        }
        assert!(
            matches!(poll.status, SearchStatus::Running),
            "expected Running or Cancelled while cancellation propagates, got {:?}",
            poll.status
        );
        false
    });

    viewer().close_session(sid).unwrap();
}

#[test]
fn search_poll_after_cancel_surfaces_cancelled_then_idle_after_new_start() {
    // Pins the full `Running → Cancelled` transition contract:
    // 1. Cancelling a running search must surface as `Cancelled` on poll (not silently flip to Idle,
    //    which would erase the user-visible "search was cancelled" signal).
    // 2. Starting a fresh search after a cancel resets the observable status: the new search either
    //    reports `Running` while in flight or `Done` if it finishes between calls.
    let dir = create_test_dir("search_cancel_transition");
    let file = write_test_file(&dir, "test.txt", "hello world\n");

    let open_result = viewer()
        .open_session(&app_path_of_native(&file), &root_volume_id())
        .unwrap();
    let sid = &open_result.session_id;

    cancel_a_running_search(sid, "hello");

    wait_until(Duration::from_secs(2), "poll to observe Cancelled", || {
        matches!(
            viewer().search_poll(sid, 0).expect("search poll").status,
            SearchStatus::Cancelled
        )
    });

    // Starting a fresh search must reset the observable status.
    viewer().search_start(sid, "world".to_string(), literal_mode()).unwrap();
    let poll_after_restart = viewer().search_poll(sid, 0).unwrap();
    assert!(
        matches!(poll_after_restart.status, SearchStatus::Running | SearchStatus::Done),
        "fresh search_start must clear the Cancelled state; got {:?}",
        poll_after_restart.status
    );

    viewer().close_session(sid).unwrap();
}

#[test]
fn search_poll_no_active_search() {
    let dir = create_test_dir("poll_idle");
    let file = write_test_file(&dir, "test.txt", "test\n");

    let open_result = viewer()
        .open_session(&app_path_of_native(&file), &root_volume_id())
        .unwrap();
    let sid = &open_result.session_id;

    let poll = viewer().search_poll(sid, 0).unwrap();
    assert!(matches!(poll.status, SearchStatus::Idle));

    viewer().close_session(sid).unwrap();
}

#[test]
fn search_poll_reports_match_limit() {
    let dir = create_test_dir("search_limit");
    // "a" appears twice per line ("aa"), need enough lines to exceed the cap
    let content = "aa\n".repeat(MAX_SEARCH_MATCHES + 1000);
    let file = write_test_file(&dir, "test.txt", &content);

    let open_result = viewer()
        .open_session(&app_path_of_native(&file), &root_volume_id())
        .unwrap();
    let sid = &open_result.session_id;

    viewer().search_start(sid, "a".to_string(), literal_mode()).unwrap();

    wait_until(Duration::from_secs(2), "the search to complete", || {
        let poll = viewer().search_poll(sid, 0).expect("search poll");
        if !matches!(poll.status, SearchStatus::Done) {
            return false;
        }
        assert_eq!(poll.new_matches.len(), MAX_SEARCH_MATCHES);
        assert_eq!(poll.total_match_count, MAX_SEARCH_MATCHES);
        assert!(poll.match_limit_reached);
        // Should have stopped early (not scanned the whole file)
        assert!(poll.bytes_scanned < poll.total_bytes);
        true
    });

    viewer().close_session(sid).unwrap();
}

#[test]
fn search_poll_incremental_delivery() {
    let dir = create_test_dir("search_incremental");
    let file = write_test_file(&dir, "test.txt", "aaa\nbbb\naaa\nbbb\naaa\n");

    let open_result = viewer()
        .open_session(&app_path_of_native(&file), &root_volume_id())
        .unwrap();
    let sid = &open_result.session_id;

    viewer().search_start(sid, "aaa".to_string(), literal_mode()).unwrap();

    wait_until(Duration::from_secs(1), "the search to finish", || {
        matches!(
            viewer().search_poll(sid, 0).expect("search poll").status,
            SearchStatus::Done
        )
    });

    // since_index=0 returns all 3 matches
    let poll_all = viewer().search_poll(sid, 0).unwrap();
    assert_eq!(poll_all.new_matches.len(), 3);
    assert_eq!(poll_all.total_match_count, 3);

    // since_index=2 returns only the last match
    let poll_delta = viewer().search_poll(sid, 2).unwrap();
    assert_eq!(poll_delta.new_matches.len(), 1);
    assert_eq!(poll_delta.total_match_count, 3);
    assert_eq!(poll_delta.new_matches[0].row, 4); // 5th line (0-indexed)

    // since_index=3 (caught up) returns no new matches
    let poll_none = viewer().search_poll(sid, 3).unwrap();
    assert_eq!(poll_none.new_matches.len(), 0);
    assert_eq!(poll_none.total_match_count, 3);

    viewer().close_session(sid).unwrap();
}

// ─── Step 1.2: per-match cancellation ──────────────────────────────────────────────

#[test]
fn search_pre_cancelled_starts_and_finishes_quickly() {
    // Setting the cancel flag before search_start completes should produce a
    // Cancelled status within a short wall-clock budget.
    let dir = create_test_dir("search_pre_cancel");
    // ~50 MB file, plenty of matches per line.
    let line_with_a: String = "a".repeat(1_000) + "\n";
    let content: String = line_with_a.repeat(50_000);
    let file = write_test_file(&dir, "test.txt", &content);

    let open_result = viewer()
        .open_session(&app_path_of_native(&file), &root_volume_id())
        .unwrap();
    let sid = &open_result.session_id;

    viewer().search_start(sid, "a".to_string(), literal_mode()).unwrap();
    viewer().search_cancel(sid).unwrap();

    wait_until(
        Duration::from_millis(1_500),
        "the search to reach a terminal status after the cancel",
        || {
            matches!(
                viewer().search_poll(sid, 0).expect("search poll").status,
                SearchStatus::Cancelled | SearchStatus::Done
            )
        },
    );

    viewer().close_session(sid).unwrap();
}

// ─── Step 1.4: watchdog protocol ───────────────────────────────────────────────────

#[test]
fn test_worker_done_after_watchdog_cancelled_is_sticky() {
    // Simulate the race the round-3 review caught: the watchdog has already
    // written `Cancelled`, then the worker tries to write its natural verdict.
    // The conditional in `finalize_search_status` must keep `Cancelled`.
    use std::sync::atomic::AtomicBool;
    use std::sync::{Arc, Mutex};

    let status = Arc::new(Mutex::new(SearchStatus::Cancelled));
    let cancel = Arc::new(AtomicBool::new(true));

    session::finalize_search_status(&status, &cancel, /* errored */ false);
    assert!(
        matches!(*status.lock().unwrap(), SearchStatus::Cancelled),
        "finalize must keep Cancelled when the watchdog already wrote it"
    );

    // Same race, errored worker.
    session::finalize_search_status(&status, &cancel, /* errored */ true);
    assert!(
        matches!(*status.lock().unwrap(), SearchStatus::Cancelled),
        "finalize must keep Cancelled even when the worker errored"
    );
}

#[test]
fn test_finalize_writes_done_when_worker_finishes_naturally() {
    use std::sync::atomic::AtomicBool;
    use std::sync::{Arc, Mutex};

    let status = Arc::new(Mutex::new(SearchStatus::Running));
    let cancel = Arc::new(AtomicBool::new(false));

    session::finalize_search_status(&status, &cancel, false);
    assert!(matches!(*status.lock().unwrap(), SearchStatus::Done));
}

#[test]
fn test_finalize_writes_cancelled_when_cancel_observed() {
    use std::sync::atomic::AtomicBool;
    use std::sync::{Arc, Mutex};

    let status = Arc::new(Mutex::new(SearchStatus::Running));
    let cancel = Arc::new(AtomicBool::new(true));

    session::finalize_search_status(&status, &cancel, false);
    assert!(matches!(*status.lock().unwrap(), SearchStatus::Cancelled));
}

#[test]
fn test_watchdog_forces_cancel_when_worker_ignores_flag() {
    // Spawn `run_search_watchdog` against a fake worker that never observes
    // the cancel flag (it just keeps the status at `Running`). The watchdog
    // must wait out its budget, then transition the status to `Cancelled`.
    use std::sync::atomic::AtomicBool;
    use std::sync::{Arc, Mutex};

    let status = Arc::new(Mutex::new(SearchStatus::Running));
    let cancel = Arc::new(AtomicBool::new(false));

    let watchdog_status = status.clone();
    let watchdog_cancel = cancel.clone();
    let handle = thread::spawn(move || session::run_search_watchdog(watchdog_cancel, watchdog_status));

    // No delay needed: the watchdog's first poll is a 250 ms tick away, and the status stays
    // `Running` for the whole test, so it always reads a running worker before it reads this flag.
    cancel.store(true, std::sync::atomic::Ordering::Relaxed);

    let start = std::time::Instant::now();
    handle.join().unwrap();
    let elapsed = start.elapsed();

    assert!(
        matches!(*status.lock().unwrap(), SearchStatus::Cancelled),
        "watchdog must write Cancelled"
    );
    // The flag is seen on the first poll at the latest, then the budget runs out, so the ideal
    // is one poll plus the budget (1.25 s). Each of those five sleeps overshoots on a loaded
    // machine: a 3-core CI runner took 1.63 s. The slack absorbs that and still fails a watchdog
    // that waits a whole extra budget or never fires.
    const SCHEDULING_SLACK: Duration = Duration::from_millis(750);
    assert!(
        elapsed >= session::SEARCH_WATCHDOG_BUDGET,
        "watchdog must give the worker its full budget first, fired after {elapsed:?}"
    );
    let ceiling = session::SEARCH_WATCHDOG_POLL + session::SEARCH_WATCHDOG_BUDGET + SCHEDULING_SLACK;
    assert!(
        elapsed < ceiling,
        "watchdog took too long: {elapsed:?} (ceiling {ceiling:?})"
    );
}

#[test]
fn test_watchdog_exits_when_worker_finishes_first() {
    // The watchdog must not write Cancelled if the worker reaches Done first
    // (with no cancel signalled).
    use std::sync::atomic::AtomicBool;
    use std::sync::{Arc, Mutex};

    let status = Arc::new(Mutex::new(SearchStatus::Running));
    let cancel = Arc::new(AtomicBool::new(false));

    let watchdog_status = status.clone();
    let watchdog_cancel = cancel.clone();
    let handle = thread::spawn(move || session::run_search_watchdog(watchdog_cancel, watchdog_status));

    // The watchdog's first poll is a 250 ms tick away, so `Done` is in place before it looks.
    *status.lock().unwrap() = SearchStatus::Done;

    handle.join().unwrap();
    assert!(
        matches!(*status.lock().unwrap(), SearchStatus::Done),
        "watchdog must not clobber Done"
    );
}

#[test]
fn test_new_search_after_watchdog_cancelled_starts_clean() {
    // After a Cancelled verdict, starting a fresh search must reset the status.
    let dir = create_test_dir("watchdog_reset");
    let file = write_test_file(&dir, "test.txt", "hello\nworld\n");
    let open_result = viewer()
        .open_session(&app_path_of_native(&file), &root_volume_id())
        .unwrap();
    let sid = &open_result.session_id;

    cancel_a_running_search(sid, "hello");

    wait_until(Duration::from_secs(2), "poll to observe Cancelled", || {
        matches!(
            viewer().search_poll(sid, 0).expect("search poll").status,
            SearchStatus::Cancelled
        )
    });

    // Fresh search must clear the Cancelled state.
    viewer().search_start(sid, "world".to_string(), literal_mode()).unwrap();
    let poll = viewer().search_poll(sid, 0).unwrap();
    assert!(
        matches!(poll.status, SearchStatus::Running | SearchStatus::Done),
        "fresh search after Cancelled must start clean, got {:?}",
        poll.status
    );

    viewer().close_session(sid).unwrap();
}

// ─── Step 1.5: invalid query surface ──────────────────────────────────────────────

#[test]
fn test_invalid_regex_surfaces_as_invalid_query_status() {
    let dir = create_test_dir("invalid_regex");
    let file = write_test_file(&dir, "test.txt", "hello\n");
    let sid = viewer()
        .open_session(&app_path_of_native(&file), &root_volume_id())
        .unwrap()
        .session_id;

    let mode = SearchMode {
        use_regex: true,
        case_sensitive: true,
    };
    // `(unclosed` is invalid syntax.
    viewer().search_start(&sid, "(unclosed".to_string(), mode).unwrap();

    let poll = viewer().search_poll(&sid, 0).unwrap();
    match poll.status {
        SearchStatus::InvalidQuery { message } => {
            assert!(!message.is_empty(), "invalid-query message must be non-empty");
        }
        other => panic!("expected InvalidQuery, got {:?}", other),
    }

    viewer().close_session(&sid).unwrap();
}

#[test]
fn test_multiline_regex_surfaces_as_invalid_query_status() {
    let dir = create_test_dir("multiline_regex");
    let file = write_test_file(&dir, "test.txt", "hello\n");
    let sid = viewer()
        .open_session(&app_path_of_native(&file), &root_volume_id())
        .unwrap()
        .session_id;

    let mode = SearchMode {
        use_regex: true,
        case_sensitive: true,
    };
    viewer().search_start(&sid, "(?s).".to_string(), mode).unwrap();

    let poll = viewer().search_poll(&sid, 0).unwrap();
    assert!(
        matches!(poll.status, SearchStatus::InvalidQuery { .. }),
        "expected InvalidQuery, got {:?}",
        poll.status
    );

    viewer().close_session(&sid).unwrap();
}

#[test]
fn test_regex_search_returns_matches() {
    let dir = create_test_dir("regex_search");
    let file = write_test_file(&dir, "test.txt", "a123\nb456\nc789\n");
    let sid = viewer()
        .open_session(&app_path_of_native(&file), &root_volume_id())
        .unwrap()
        .session_id;

    let mode = SearchMode {
        use_regex: true,
        case_sensitive: true,
    };
    viewer().search_start(&sid, r"\d+".to_string(), mode).unwrap();

    wait_until(Duration::from_secs(2), "the regex search to complete", || {
        let poll = viewer().search_poll(&sid, 0).expect("search poll");
        if !matches!(poll.status, SearchStatus::Done) {
            return false;
        }
        assert_eq!(poll.total_match_count, 3);
        true
    });

    viewer().close_session(&sid).unwrap();
}
