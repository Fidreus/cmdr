//! Tests for ViewerSession orchestrator.

use cmdr_fs::volume::root_volume_id;
use std::fs;

use std::sync::atomic::AtomicBool;
use std::time::Duration;

use super::FULL_LOAD_THRESHOLD;
use super::session_store::BackendType;
use super::session_test_support::{create_test_dir, upgraded_to_line_index, write_test_file};
use crate::session_test_support::viewer;
use cmdr_fs::testing::{app_path_of_native, app_path_of_wire, wait_until};

#[test]
fn open_small_file_uses_full_load() {
    let dir = create_test_dir("small");
    let file = write_test_file(&dir, "test.txt", "hello\nworld\n");

    let result = viewer()
        .open_session(&app_path_of_native(&file), &root_volume_id())
        .unwrap();
    assert_eq!(result.file_name, "test.txt");
    assert_eq!(result.total_bytes, 12);
    assert_eq!(result.total_lines, Some(2));
    assert!(matches!(result.backend_type, BackendType::FullLoad));
    assert!(result.capabilities.supports_line_seek);
    assert!(result.capabilities.knows_total_lines);

    // Initial lines should be populated
    assert!(!result.initial_lines.rows.is_empty());
    assert_eq!(result.initial_lines.first_row_number, 0);

    // Cleanup session
    viewer().close_session(&result.session_id).unwrap();
}

#[test]
fn raw_bytes_preserve_controls_and_high_bytes_across_offsets() {
    let dir = create_test_dir("raw_bytes");
    let file = dir.join("sample.bin");
    fs::write(&file, [0, b'\n', 0x80, 0xff, b'A']).unwrap();
    let opened = viewer()
        .open_session(&app_path_of_native(&file), &root_volume_id())
        .unwrap();

    assert_eq!(viewer().get_bytes(&opened.session_id, 0, 3).unwrap(), [0, b'\n', 0x80]);
    assert_eq!(viewer().get_bytes(&opened.session_id, 3, 10).unwrap(), [0xff, b'A']);
    assert!(viewer().get_bytes(&opened.session_id, 5, 10).unwrap().is_empty());
    assert_eq!(viewer().get_bytes(&opened.session_id, 0, usize::MAX).unwrap().len(), 5);

    viewer().close_session(&opened.session_id).unwrap();
}

#[test]
fn open_large_file_uses_byte_seek() {
    let dir = create_test_dir("large");
    // Create a file larger than FULL_LOAD_THRESHOLD
    let line = "x".repeat(100) + "\n";
    let line_count = (FULL_LOAD_THRESHOLD as usize / line.len()) + 100;
    let content: String = line.repeat(line_count);
    let file = write_test_file(&dir, "big.txt", &content);

    let result = viewer()
        .open_session(&app_path_of_native(&file), &root_volume_id())
        .unwrap();
    assert!(result.total_bytes > FULL_LOAD_THRESHOLD);
    assert!(matches!(result.backend_type, BackendType::ByteSeek));
    assert!(!result.capabilities.supports_line_seek);
    assert!(!result.capabilities.knows_total_lines);

    // Should still have initial lines
    assert!(!result.initial_lines.rows.is_empty());

    viewer().close_session(&result.session_id).unwrap();
}

#[test]
fn open_not_found() {
    let result = viewer().open_session(&app_path_of_wire("/nonexistent_session_test.txt"), &root_volume_id());
    assert!(result.is_err());
}

#[test]
fn open_directory_fails() {
    let dir = create_test_dir("dir_fail");
    let result = viewer().open_session(&app_path_of_native(&dir), &root_volume_id());
    assert!(result.is_err());
}

#[test]
fn get_lines_after_open() {
    let dir = create_test_dir("get_lines");
    let file = write_test_file(&dir, "test.txt", "a\nb\nc\nd\ne\n");

    let open_result = viewer()
        .open_session(&app_path_of_native(&file), &root_volume_id())
        .unwrap();

    let chunk = viewer()
        .get_lines(
            &open_result.session_id,
            super::SeekTarget::Row(2),
            3,
            &AtomicBool::new(false),
        )
        .unwrap();
    assert_eq!(chunk.first_row_number, 2);
    assert_eq!(chunk.texts(), vec!["c", "d", "e"]);

    viewer().close_session(&open_result.session_id).unwrap();
}

#[test]
fn get_lines_invalid_session() {
    let result = viewer().get_lines(
        "nonexistent-session-id",
        super::SeekTarget::Row(0),
        10,
        &AtomicBool::new(false),
    );
    assert!(result.is_err());
}

#[test]
fn close_session_cleans_up() {
    let dir = create_test_dir("close");
    let file = write_test_file(&dir, "test.txt", "test\n");

    let open_result = viewer()
        .open_session(&app_path_of_native(&file), &root_volume_id())
        .unwrap();
    let sid = open_result.session_id.clone();

    // Session should work
    assert!(
        viewer()
            .get_lines(&sid, super::SeekTarget::Row(0), 1, &AtomicBool::new(false))
            .is_ok()
    );

    // Close it
    viewer().close_session(&sid).unwrap();

    // Now it should fail
    assert!(
        viewer()
            .get_lines(&sid, super::SeekTarget::Row(0), 1, &AtomicBool::new(false))
            .is_err()
    );
}

/// Closing one window's session leaves every other window tied to its own.
#[test]
fn closing_one_windows_session_keeps_the_other_windows_link() {
    let dir = create_test_dir("window_links");
    let open = |name: &str, label: &str| {
        let file = write_test_file(&dir, name, "text\n");
        let sid = viewer()
            .open_session(&app_path_of_native(&file), &root_volume_id())
            .unwrap()
            .session_id;
        viewer().register_window_session(label, &sid);
        sid
    };
    let first = open("a.txt", "viewer-links-1");
    let second = open("b.txt", "viewer-links-2");
    let is_open = |sid: &str| viewer().get_session_status(sid).is_ok();

    viewer().close_session(&first).unwrap();
    assert!(!is_open(&first) && is_open(&second));
    viewer().close_session_for_window("viewer-links-2");
    assert!(!is_open(&second));
}

/// One answer of raw bytes is bounded, whatever was asked for.
#[test]
fn raw_bytes_come_at_most_64_kib_at_a_time() {
    let dir = create_test_dir("raw_cap");
    let file = write_test_file(&dir, "big.txt", &"x".repeat(200_000));
    let sid = viewer()
        .open_session(&app_path_of_native(&file), &root_volume_id())
        .unwrap()
        .session_id;
    assert_eq!(viewer().get_bytes(&sid, 0, 100_000).unwrap().len(), 65_536);
    assert_eq!(viewer().get_bytes(&sid, 199_990, 100_000).unwrap().len(), 10);
    viewer().close_session(&sid).unwrap();
}

#[test]
fn large_file_upgrades_to_line_index() {
    let dir = create_test_dir("upgrade");
    // Create a file larger than FULL_LOAD_THRESHOLD (1 MB) with known lines.
    // Each line is ~115 bytes ("line 00000000 " + 100 x's + "\n").
    let padding = "x".repeat(100);
    let line_count = (FULL_LOAD_THRESHOLD as usize / 100) + 200;
    let content: String = (0..line_count)
        .map(|i| format!("line {:08} {}\n", i, padding))
        .collect();
    let file = write_test_file(&dir, "upgrade.txt", &content);

    let open_result = viewer()
        .open_session(&app_path_of_native(&file), &root_volume_id())
        .unwrap();
    let sid = &open_result.session_id;

    // Initially ByteSeek
    assert!(matches!(open_result.backend_type, BackendType::ByteSeek));

    wait_until(
        Duration::from_secs(3),
        "the background upgrade to LineIndex to finish",
        || upgraded_to_line_index(sid),
    );

    // On LineIndex a `Line` target lands on exactly that line, so the chunk reports it back.
    let chunk = viewer()
        .get_lines(sid, super::SeekTarget::Row(10), 3, &AtomicBool::new(false))
        .unwrap();
    assert_eq!(chunk.first_row_number, 10);
    assert_eq!(chunk.texts().len(), 3);
    assert!(chunk.texts()[0].starts_with("line 00000010 "));

    viewer().close_session(sid).unwrap();
}

#[test]
fn multiple_sessions() {
    let dir = create_test_dir("multi");
    let file1 = write_test_file(&dir, "a.txt", "file a\n");
    let file2 = write_test_file(&dir, "b.txt", "file b\n");

    let res1 = viewer()
        .open_session(&app_path_of_native(&file1), &root_volume_id())
        .unwrap();
    let res2 = viewer()
        .open_session(&app_path_of_native(&file2), &root_volume_id())
        .unwrap();

    assert_ne!(res1.session_id, res2.session_id);
    assert_eq!(res1.file_name, "a.txt");
    assert_eq!(res2.file_name, "b.txt");

    // Both should work independently
    let chunk1 = viewer()
        .get_lines(&res1.session_id, super::SeekTarget::Row(0), 1, &AtomicBool::new(false))
        .unwrap();
    let chunk2 = viewer()
        .get_lines(&res2.session_id, super::SeekTarget::Row(0), 1, &AtomicBool::new(false))
        .unwrap();
    assert_eq!(chunk1.texts()[0], "file a");
    assert_eq!(chunk2.texts()[0], "file b");

    viewer().close_session(&res1.session_id).unwrap();
    viewer().close_session(&res2.session_id).unwrap();
}
