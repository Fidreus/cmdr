//! Tests for the encodings a session offers and the switch between them, index rebuild included.

use super::session;
use super::session_store::BackendType;
use super::session_test_support::{
    GATE_TIMEOUT, append_test_file, create_test_dir, upgraded_to_line_index, write_test_file,
};
use super::{FULL_LOAD_THRESHOLD, FileEncoding};
use crate::session_test_support::viewer;
use cmdr_fs::testing::{app_path_of_native, wait_until};
use cmdr_fs::volume::root_volume_id;
use std::fs;
use std::sync::atomic::AtomicBool;
use std::time::Duration;

// -- Encoding-switch tests --------------------------------------------------------

fn encode_utf16_le(s: &str) -> Vec<u8> {
    let mut out = Vec::new();
    for ch in s.encode_utf16() {
        out.extend_from_slice(&ch.to_le_bytes());
    }
    out
}

#[test]
fn get_encoding_options_returns_detected_and_all() {
    let dir = create_test_dir("enc_options");
    // UTF-8 with high-bit Latin-1 (Windows-1252-detectable).
    let file = dir.join("latin1.txt");
    fs::write(&file, b"caf\xE9\n").unwrap();

    let result = viewer()
        .open_session(&app_path_of_native(&file), &root_volume_id())
        .unwrap();
    let opts = viewer().get_encoding_options(&result.session_id).unwrap();
    assert_eq!(opts.detected, FileEncoding::Windows1252);
    assert_eq!(opts.current, FileEncoding::Windows1252);
    assert!(opts.all.len() >= 8, "expected all 8 encodings, got {}", opts.all.len());
    assert!(opts.all.iter().any(|c| c.encoding == FileEncoding::Utf8));
    assert!(opts.all.iter().any(|c| c.encoding == FileEncoding::Utf16Le));

    viewer().close_session(&result.session_id).unwrap();
}

#[test]
fn set_encoding_full_load_swaps_decoder() {
    let dir = create_test_dir("enc_full_load_swap");
    // 0xE9 = 'é' in Windows-1252 / 'í' in Mac Roman / lone 0xE9 in UTF-8 is U+FFFD.
    let file = dir.join("bytes.txt");
    fs::write(&file, b"caf\xE9\n").unwrap();
    let result = viewer()
        .open_session(&app_path_of_native(&file), &root_volume_id())
        .unwrap();
    assert!(matches!(result.backend_type, BackendType::FullLoad));

    // Currently Windows-1252 (detected): line should decode as "café".
    let chunk = viewer()
        .get_lines(
            &result.session_id,
            super::SeekTarget::Row(0),
            1,
            &AtomicBool::new(false),
        )
        .unwrap();
    assert_eq!(chunk.texts()[0], "café");

    // Force UTF-8: the high byte becomes U+FFFD.
    viewer().set_encoding(&result.session_id, FileEncoding::Utf8).unwrap();
    let chunk = viewer()
        .get_lines(
            &result.session_id,
            super::SeekTarget::Row(0),
            1,
            &AtomicBool::new(false),
        )
        .unwrap();
    assert_eq!(chunk.texts()[0], "caf\u{FFFD}");

    viewer().close_session(&result.session_id).unwrap();
}

#[test]
fn set_encoding_large_file_utf8_to_utf16_rebuilds_under_new_encoding() {
    let dir = create_test_dir("enc_large_utf16_rebuild");
    // Build a > 1 MB file in UTF-16 LE so the backend ends up as ByteSeek + LineIndex.
    let line_utf16 = encode_utf16_le("hello world\n");
    let line_count = (FULL_LOAD_THRESHOLD as usize / line_utf16.len()) + 200;
    let mut bytes = Vec::with_capacity(line_utf16.len() * line_count);
    for _ in 0..line_count {
        bytes.extend_from_slice(&line_utf16);
    }
    let file = dir.join("big-utf16.txt");
    fs::write(&file, &bytes).unwrap();

    let result = viewer()
        .open_session(&app_path_of_native(&file), &root_volume_id())
        .unwrap();
    // Detector should already pick UTF-16 LE via parity. Decode of line 0 = "hello world".
    let initial = result.initial_lines.texts();
    assert!(
        initial.iter().any(|l| l == "hello world"),
        "expected 'hello world' lines, got {:?}",
        initial.iter().take(3).collect::<Vec<_>>()
    );

    // Force UTF-8: each "hello world" line becomes a garbled string (every other byte 0x00),
    // but the backend doesn't crash and `get_lines` still returns content.
    viewer().set_encoding(&result.session_id, FileEncoding::Utf8).unwrap();
    // The rebuild runs on a background thread; the encoding it reports must never wobble
    // while it does.
    wait_until(Duration::from_secs(8), "the background rebuild to complete", || {
        let opts = viewer()
            .get_encoding_options(&result.session_id)
            .expect("encoding options");
        assert_eq!(opts.current, FileEncoding::Utf8);
        !viewer().test_only_rebuilding_active(&result.session_id)
    });

    viewer().close_session(&result.session_id).unwrap();
}

#[test]
fn test_append_during_encoding_rebuild_not_dropped() {
    // The drain-and-swap protocol: a watcher Grew(eof) event queued in
    // session.pending_grew during the rebuild must be picked up by the rebuild
    // thread's swap critical section, so the final LineIndex covers the new EOF
    // (not just the pre-rebuild EOF).
    //
    // We simulate the watcher by calling test_only_push_pending_grew directly
    // (the real watcher has its own tests).
    let dir = create_test_dir("enc_append_during_rebuild");
    // Start with a > 1 MB Windows-1252 file.
    let line = "x".repeat(80) + "\n";
    let line_count = (FULL_LOAD_THRESHOLD as usize / line.len()) + 200;
    let content: String = line.repeat(line_count);
    let file = dir.join("big.txt");
    fs::write(&file, &content).unwrap();
    let original_size = fs::metadata(&file).unwrap().len();

    let result = viewer()
        .open_session(&app_path_of_native(&file), &root_volume_id())
        .unwrap();
    // Wait for the initial ByteSeek -> LineIndex upgrade to finish so the
    // pending_grew queue only exercises the rebuild's drain, not the
    // upgrade's. (Otherwise the upgrade could drain our queued EOF before
    // the rebuild ever sees it.)
    wait_until(
        Duration::from_secs(8),
        "the initial upgrade to LineIndex to finish",
        || upgraded_to_line_index(&result.session_id),
    );

    // Park the rebuild with its scan already done, so the 10 KB we append next
    // is invisible to the rebuilt index and can only arrive via the drain.
    session::test_gate::REBUILD_PRE_DRAIN.arm();
    // Force a non-instant encoding swap (UTF-8 -> UTF-16 LE) so the rebuild runs.
    viewer()
        .set_encoding(&result.session_id, FileEncoding::Utf16Le)
        .unwrap();
    session::test_gate::REBUILD_PRE_DRAIN.wait_until_reached(GATE_TIMEOUT);

    // Even byte count, so the appended block stays whole UTF-16 code units.
    let suffix = "y".repeat(9_999) + "\n";
    let new_size = append_test_file(&file, &suffix);
    assert!(new_size > original_size);

    // Queue the new EOF; the rebuild's drain-and-swap protocol must observe it.
    viewer().test_only_push_pending_grew(&result.session_id, new_size);
    session::test_gate::REBUILD_PRE_DRAIN.release();

    wait_until(Duration::from_secs(10), "the rebuild to finish", || {
        !viewer().test_only_rebuilding_active(&result.session_id)
    });

    // The final backend should cover the FULL new_size (not the pre-append size).
    // We can't read total_bytes directly from outside; use get_lines with a Fraction
    // target near 1.0 — the chunk's `total_bytes` field reflects the backend's
    // current total.
    let chunk = viewer()
        .get_lines(
            &result.session_id,
            super::SeekTarget::Fraction(0.0),
            1,
            &AtomicBool::new(false),
        )
        .unwrap();
    assert_eq!(
        chunk.total_bytes, new_size,
        "rebuild must absorb the queued append (drain-and-swap protocol)"
    );

    viewer().close_session(&result.session_id).unwrap();
}

#[test]
fn test_set_encoding_during_rebuild_serialization() {
    // Two `set_encoding` calls in rapid succession: the first one is cancelled
    // by the second's `prev_cancel.store(true)`. Only the final encoding ends
    // up on the session, and only one rebuild ever succeeds in storing.
    let dir = create_test_dir("enc_serialize");
    let line = "x".repeat(100) + "\n";
    let line_count = (FULL_LOAD_THRESHOLD as usize / line.len()) + 200;
    let content = line.repeat(line_count);
    let file = write_test_file(&dir, "rebuild.txt", &content);

    let result = viewer()
        .open_session(&app_path_of_native(&file), &root_volume_id())
        .unwrap();
    let sid = result.session_id.clone();

    // Wait for the initial upgrade so we test the rebuild path, not the
    // upgrade path.
    wait_until(
        Duration::from_secs(8),
        "the initial upgrade to LineIndex to finish",
        || upgraded_to_line_index(&sid),
    );

    // Park the next rebuild so the first set_encoding is provably superseded
    // by the second BEFORE its scan starts.
    session::test_gate::REBUILD_PRE_SCAN.arm();
    let stores_before = session::test_gate::rebuild_store_count();
    let exits_before = session::test_gate::rebuild_exit_count();

    // First call: its rebuild thread parks at the gate.
    viewer().set_encoding(&sid, FileEncoding::Utf16Le).unwrap();
    session::test_gate::REBUILD_PRE_SCAN.wait_until_reached(GATE_TIMEOUT);
    // Second call lands while the first is held; it cancels the in-flight
    // rebuild and installs its own. The gate is one-shot, so this rebuild
    // runs straight through.
    viewer().set_encoding(&sid, FileEncoding::Utf16Be).unwrap();
    // Release the superseded thread; it must notice it's no longer the owner
    // and bail instead of storing its stale backend.
    session::test_gate::REBUILD_PRE_SCAN.release();

    // Wait for BOTH rebuild threads to exit, not just for `rebuilding` to
    // clear. The winner clears that flag while the superseded thread is still
    // running, so asserting earlier would race right past a late stale store.
    wait_until(Duration::from_secs(15), "both rebuild threads to finish", || {
        session::test_gate::rebuild_exit_count() >= exits_before + 2
    });
    assert_eq!(
        session::test_gate::rebuild_exit_count(),
        exits_before + 2,
        "exactly two rebuild threads may run"
    );
    assert!(!viewer().test_only_rebuilding_active(&sid), "rebuild must settle");

    assert_eq!(
        session::test_gate::rebuild_store_count(),
        stores_before + 1,
        "exactly one rebuild may store: the superseded one must discard its backend"
    );

    let opts = viewer().get_encoding_options(&sid).unwrap();
    assert_eq!(
        opts.current,
        FileEncoding::Utf16Be,
        "only the latest set_encoding call must win"
    );

    viewer().close_session(&sid).unwrap();
}

#[test]
fn test_set_encoding_ascii_compatible_is_instant() {
    // For ASCII-newline-compatible encodings with the same BOM (UTF-8 ->
    // Windows-1252), `set_encoding` should NOT trigger a LineIndex rebuild.
    // The instrumentation counter on `LineIndexBackend::open_with_encoding`
    // pins this contract.
    let dir = create_test_dir("instant_swap");
    let line = "abcd\n";
    let line_count = (FULL_LOAD_THRESHOLD as usize / line.len()) + 500;
    let content = line.repeat(line_count);
    let file = write_test_file(&dir, "instant.txt", &content);

    let result = viewer()
        .open_session(&app_path_of_native(&file), &root_volume_id())
        .unwrap();
    let sid = result.session_id.clone();

    // Wait for the initial upgrade so we count from a stable baseline.
    wait_until(
        Duration::from_secs(8),
        "the initial upgrade to LineIndex to finish",
        || upgraded_to_line_index(&sid),
    );
    let baseline = super::line_index::test_only_open_call_count();

    // UTF-8 -> Windows-1252: same byte layout (no BOM, ASCII-compatible).
    viewer().set_encoding(&sid, FileEncoding::Windows1252).unwrap();

    wait_until(Duration::from_secs(3), "any in-flight rebuild to settle", || {
        !viewer().test_only_rebuilding_active(&sid)
    });

    let post = super::line_index::test_only_open_call_count();
    assert_eq!(
        post, baseline,
        "instant swap must NOT re-open LineIndex (baseline={}, post={})",
        baseline, post
    );

    let opts = viewer().get_encoding_options(&sid).unwrap();
    assert_eq!(opts.current, FileEncoding::Windows1252);

    viewer().close_session(&sid).unwrap();
}

/// Over 1 MB of `caf\xE9` lines, so it opens on ByteSeek as Windows-1252 with an upgrade
/// behind it.
fn big_latin1_file(dir: &std::path::Path) -> std::path::PathBuf {
    let file = dir.join("latin1.txt");
    fs::write(&file, b"caf\xE9\n".repeat(FULL_LOAD_THRESHOLD as usize / 5 + 500)).unwrap();
    file
}

fn first_row(sid: &str) -> String {
    viewer()
        .get_lines(sid, super::SeekTarget::Row(0), 1, &AtomicBool::new(false))
        .unwrap()
        .texts()[0]
        .to_string()
}

/// The upgrade that opened with the file scans in the encoding detected at open. A switch
/// made while it runs has to win: the index that lands is in the encoding the user picked.
#[test]
fn an_encoding_picked_while_the_file_is_still_indexing_stays_picked() {
    for picked in [FileEncoding::MacRoman, FileEncoding::Utf16Le] {
        let dir = create_test_dir("enc_during_upgrade");
        let file = big_latin1_file(&dir);
        let exits_before = session::test_gate::upgrade_exit_count();
        session::test_gate::UPGRADE_PRE_DRAIN.arm();
        let sid = viewer()
            .open_session(&app_path_of_native(&file), &root_volume_id())
            .unwrap()
            .session_id;
        session::test_gate::UPGRADE_PRE_DRAIN.wait_until_reached(GATE_TIMEOUT);

        viewer().set_encoding(&sid, picked).unwrap();
        let shown = first_row(&sid);
        session::test_gate::UPGRADE_PRE_DRAIN.release();
        wait_until(Duration::from_secs(5), "the first upgrade to exit", || {
            session::test_gate::upgrade_exit_count() > exits_before
        });
        wait_until(Duration::from_secs(5), "the index in the picked encoding", || {
            upgraded_to_line_index(&sid)
        });

        assert_ne!(shown, "café", "the switch shows at once ({picked:?})");
        assert_eq!(first_row(&sid), shown, "and it stays ({picked:?})");
        viewer().close_session(&sid).unwrap();
    }
}

/// A switch that needs no rescan still replaces the rebuild before it, so the session ends
/// up indexed instead of saying it's indexing for good.
#[test]
fn a_decoder_only_switch_during_a_rebuild_still_ends_indexed() {
    let dir = create_test_dir("enc_instant_during_rebuild");
    let file = big_latin1_file(&dir);
    let sid = viewer()
        .open_session(&app_path_of_native(&file), &root_volume_id())
        .unwrap()
        .session_id;
    wait_until(Duration::from_secs(5), "the initial upgrade", || {
        upgraded_to_line_index(&sid)
    });
    viewer().set_encoding(&sid, FileEncoding::Utf16Le).unwrap();
    wait_until(Duration::from_secs(5), "the UTF-16 rebuild", || {
        upgraded_to_line_index(&sid)
    });

    let exits_before = session::test_gate::rebuild_exit_count();
    session::test_gate::REBUILD_PRE_DRAIN.arm();
    viewer().set_encoding(&sid, FileEncoding::Utf8).unwrap();
    session::test_gate::REBUILD_PRE_DRAIN.wait_until_reached(GATE_TIMEOUT);
    viewer().set_encoding(&sid, FileEncoding::MacRoman).unwrap();
    session::test_gate::REBUILD_PRE_DRAIN.release();
    wait_until(Duration::from_secs(5), "the superseded rebuild to exit", || {
        session::test_gate::rebuild_exit_count() > exits_before
    });

    wait_until(Duration::from_secs(5), "the last switch to end indexed", || {
        upgraded_to_line_index(&sid)
    });
    assert_eq!(first_row(&sid), "caf\u{C8}");
    viewer().close_session(&sid).unwrap();
}
