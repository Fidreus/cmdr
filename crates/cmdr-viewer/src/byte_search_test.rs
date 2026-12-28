//! Tests for the Hex and Binary views' byte search: query parsing, the streaming scan
//! (matches straddling reads, non-overlap, case folding), and the session's start, poll,
//! and cancel.

use cmdr_fs::volume::root_volume_id;
use std::sync::Arc;
use std::time::Duration;

use cmdr_fs::testing::{app_path_of_native, wait_until};
use proptest::prelude::*;

use super::byte_search::{
    ByteQuery, ByteQueryProblem, ByteScan, ByteSearchStart, MAX_BYTE_SEARCH_MATCHES, MAX_PATTERN_BYTES, Needle,
    ScanStep,
};
use super::encoding::FileEncoding;
use super::session;
use super::session_store::SearchStatus;
use super::session_test_support::{create_test_dir, viewer};
use super::source::{ByteSource, SharedSource};
use super::{SearchMode, ViewerError};

/// A file held in memory, read the way a session reads its held handle. A read past its end
/// fails the test: on a share it means "the file grew" and costs a fresh open.
struct Bytes(Vec<u8>);

impl ByteSource for Bytes {
    fn read_at(&self, offset: u64, buf: &mut [u8]) -> Result<usize, ViewerError> {
        let start = offset as usize;
        assert!(start + buf.len() <= self.0.len(), "a read past the file's end");
        buf.copy_from_slice(&self.0[start..start + buf.len()]);
        Ok(buf.len())
    }
}

fn hex(digits: &str) -> ByteQuery {
    ByteQuery::Hex {
        digits: digits.to_string(),
    }
}

fn text(text: &str, case_sensitive: bool) -> ByteQuery {
    ByteQuery::Text {
        text: text.to_string(),
        case_sensitive,
    }
}

fn needle(query: &ByteQuery, encoding: FileEncoding) -> Needle {
    Needle::parse(query, encoding).expect("the query parses")
}

/// Every match offset, scanning `file` in reads of `chunk` bytes.
fn scan_all(file: &[u8], needle: Needle, chunk: usize) -> Vec<u64> {
    let source: SharedSource = Arc::new(Bytes(file.to_vec()));
    let mut scan = ByteScan::new(source, file.len() as u64, needle);
    let mut found = Vec::new();
    while scan.step(chunk, &mut found).expect("an in-memory read") == ScanStep::More {}
    assert_eq!(scan.scanned(), file.len() as u64, "the scan read the whole file");
    found
}

/// The reference: leftmost match first, the next one past its end.
fn brute_force(file: &[u8], pattern: &[u8]) -> Vec<u64> {
    let mut found = Vec::new();
    let mut at = 0;
    while at + pattern.len() <= file.len() {
        if &file[at..at + pattern.len()] == pattern {
            found.push(at as u64);
            at += pattern.len();
        } else {
            at += 1;
        }
    }
    found
}

#[test]
fn hex_queries_take_digit_pairs_with_any_spacing_and_case() {
    let utf8 = FileEncoding::Utf8;
    assert_eq!(needle(&hex("50 4B 03 04"), utf8), needle(&hex("504b0304"), utf8));
    assert_eq!(needle(&hex(" de\tAD  be EF "), utf8).len(), 4);
    assert_eq!(Needle::parse(&hex("50 4"), utf8), Err(ByteQueryProblem::OddDigitCount));
    assert_eq!(
        Needle::parse(&hex("50 4G"), utf8),
        Err(ByteQueryProblem::NotHexDigit {
            character: "G".to_string()
        })
    );
    assert_eq!(Needle::parse(&hex("   "), utf8), Err(ByteQueryProblem::Empty));
    assert_eq!(Needle::parse(&text("", true), utf8), Err(ByteQueryProblem::Empty));
    assert_eq!(
        Needle::parse(&hex(&"00".repeat(MAX_PATTERN_BYTES + 1)), utf8),
        Err(ByteQueryProblem::TooLong {
            max_bytes: MAX_PATTERN_BYTES
        })
    );
    assert!(Needle::parse(&hex(&"00".repeat(MAX_PATTERN_BYTES)), utf8).is_ok());
}

#[test]
fn text_queries_become_the_bytes_of_the_sessions_encoding() {
    let cases: [(&str, FileEncoding, &[u8]); 7] = [
        ("é", FileEncoding::Utf8, &[0xC3, 0xA9]),
        ("é", FileEncoding::Utf8WithBom, &[0xC3, 0xA9]),
        ("Hi", FileEncoding::Utf16Le, &[0x48, 0x00, 0x69, 0x00]),
        ("Hi", FileEncoding::Utf16Be, &[0x00, 0x48, 0x00, 0x69]),
        ("€", FileEncoding::Windows1252, &[0x80]),
        ("é", FileEncoding::Iso8859_1, &[0xE9]),
        ("é", FileEncoding::MacRoman, &[0x8E]),
    ];
    for (query, encoding, bytes) in cases {
        let source: SharedSource = Arc::new(Bytes(bytes.to_vec()));
        let mut scan = ByteScan::new(source, bytes.len() as u64, needle(&text(query, true), encoding));
        let mut found = Vec::new();
        scan.step(64, &mut found).unwrap();
        assert_eq!(found, vec![0], "{query:?} in {encoding:?} is {bytes:02X?}");
    }
}

#[test]
fn a_character_the_encoding_cant_write_is_refused_by_name() {
    for (character, encoding) in [
        ("€", FileEncoding::Iso8859_1),
        ("é", FileEncoding::UsAscii),
        ("日", FileEncoding::Windows1252),
    ] {
        assert_eq!(
            Needle::parse(&text(&format!("a{character}"), true), encoding),
            Err(ByteQueryProblem::Unencodable {
                character: character.to_string(),
                encoding
            })
        );
    }
}

#[test]
fn matches_straddling_every_read_boundary_are_found_once() {
    let mut file = vec![0u8; 50];
    let pattern = [0x50, 0x4B, 0x03, 0x04];
    for at in [0, 7, 16, 23, 46] {
        file[at..at + 4].copy_from_slice(&pattern);
    }
    let expected = brute_force(&file, &pattern);
    assert_eq!(expected, vec![0, 7, 16, 23, 46]);
    for chunk in 1..=file.len() + 1 {
        assert_eq!(
            scan_all(&file, needle(&hex("50 4B 03 04"), FileEncoding::Utf8), chunk),
            expected,
            "read size {chunk}"
        );
    }
}

/// A file cut short under the scan ends the scan, with what the bytes that are left hold. ❌
/// Never a scan that asks for the missing ones forever.
#[test]
fn a_file_that_shrank_ends_the_scan() {
    struct Shrunk;
    impl ByteSource for Shrunk {
        fn read_at(&self, offset: u64, buf: &mut [u8]) -> Result<usize, ViewerError> {
            let left = b"..PK..".get(offset as usize..).unwrap_or_default();
            let n = buf.len().min(left.len());
            buf[..n].copy_from_slice(&left[..n]);
            Ok(n)
        }
    }
    let mut scan = ByteScan::new(Arc::new(Shrunk), 1000, needle(&text("PK", true), FileEncoding::Utf8));
    let mut found = Vec::new();
    let steps = (1..10).find(|_| scan.step(4, &mut found).unwrap() == ScanStep::Finished);
    assert!(steps.is_some(), "the scan still wants more after nine reads");
    assert_eq!(found, vec![2]);
}

#[test]
fn matches_never_overlap() {
    for chunk in 1..=8 {
        assert_eq!(
            scan_all(b"aaaaa", needle(&text("aa", true), FileEncoding::Utf8), chunk),
            vec![0, 2]
        );
    }
}

#[test]
fn case_insensitive_text_folds_ascii_letters_only() {
    let found = scan_all(b"xPkPK pk", needle(&text("pk", false), FileEncoding::Utf8), 3);
    assert_eq!(found, vec![1, 3, 6]);
    assert_eq!(
        scan_all(b"xPkPK pk", needle(&text("pk", true), FileEncoding::Utf8), 3),
        vec![6]
    );
    // `é` doesn't fold to `É`: only ASCII letters do.
    assert!(scan_all("É".as_bytes(), needle(&text("é", false), FileEncoding::Utf8), 2).is_empty());
}

#[test]
fn case_folding_in_utf16_never_bends_a_non_letter_byte() {
    // "aŁ" in UTF-16 LE is 61 00 41 01. The file holds "Aš" (41 00 61 01): the first
    // letter folds, but `Ł`'s 0x41 byte is part of a different character and must not.
    let query = needle(&text("aŁ", false), FileEncoding::Utf16Le);
    assert!(scan_all(&[0x41, 0x00, 0x61, 0x01], query.clone(), 4).is_empty());
    assert_eq!(scan_all(&[0x41, 0x00, 0x41, 0x01], query, 4), vec![0]);
}

proptest! {
    #[test]
    fn the_scan_agrees_with_a_brute_force_search(
        file in prop::collection::vec(0u8..4, 0..300),
        pattern in prop::collection::vec(0u8..4, 1..6),
        chunk in 1usize..64,
    ) {
        let digits: String = pattern.iter().map(|b| format!("{b:02X}")).collect();
        let found = scan_all(&file, needle(&hex(&digits), FileEncoding::Utf8), chunk);
        prop_assert_eq!(found, brute_force(&file, &pattern));
    }
}

fn wait_for_done(sid: &str) -> super::ByteSearchPoll {
    let mut last = None;
    wait_until(Duration::from_secs(10), "the byte search to finish", || {
        let poll = viewer().byte_search_poll(sid, 0).expect("byte search poll");
        let done = matches!(poll.status, SearchStatus::Done);
        last = Some(poll);
        done
    });
    last.expect("polled at least once")
}

#[test]
fn a_session_finds_every_zip_header_across_its_reads() {
    let dir = create_test_dir("byte_search_zip");
    // Past `FULL_LOAD_THRESHOLD` and two 1 MiB reads, with a header straddling each read's end.
    let mut content = vec![0xAAu8; 3 * 1024 * 1024];
    let headers = [0, 1024 * 1024 - 2, 2 * 1024 * 1024 - 1, content.len() - 4];
    for at in headers {
        content[at..at + 4].copy_from_slice(&[0x50, 0x4B, 0x03, 0x04]);
    }
    let file = dir.join("archive.zip");
    std::fs::write(&file, &content).unwrap();
    let sid = viewer()
        .open_session(&app_path_of_native(&file), &root_volume_id())
        .unwrap()
        .session_id;

    let started = viewer().byte_search_start(&sid, hex("50 4B 03 04")).unwrap();
    assert_eq!(started, ByteSearchStart::Started { pattern_length: 4 });
    let poll = wait_for_done(&sid);
    let expected: Vec<u64> = headers.iter().map(|&at| at as u64).collect();
    assert_eq!(poll.new_offsets, expected);
    assert_eq!(poll.total_match_count, 4);
    assert_eq!(poll.bytes_scanned, content.len() as u64);
    assert!(!poll.match_limit_reached);
    // A later poll carries only the delta.
    assert!(viewer().byte_search_poll(&sid, 4).unwrap().new_offsets.is_empty());

    viewer().close_session(&sid).unwrap();
}

#[test]
fn a_refused_query_answers_typed_and_runs_nothing() {
    let dir = create_test_dir("byte_search_refused");
    let file = dir.join("data.bin");
    std::fs::write(&file, b"PK\x03\x04").unwrap();
    let sid = viewer()
        .open_session(&app_path_of_native(&file), &root_volume_id())
        .unwrap()
        .session_id;

    assert_eq!(
        viewer().byte_search_start(&sid, hex("50 4")).unwrap(),
        ByteSearchStart::Refused {
            problem: ByteQueryProblem::OddDigitCount
        }
    );
    assert!(matches!(
        viewer().byte_search_poll(&sid, 0).unwrap().status,
        SearchStatus::Idle
    ));

    viewer().close_session(&sid).unwrap();
}

#[test]
fn each_poll_reads_only_its_own_kind_of_search() {
    let dir = create_test_dir("byte_search_kinds");
    let file = dir.join("notes.txt");
    std::fs::write(&file, "hello\nhello\n").unwrap();
    let sid = viewer()
        .open_session(&app_path_of_native(&file), &root_volume_id())
        .unwrap()
        .session_id;

    viewer().byte_search_start(&sid, text("hello", true)).unwrap();
    assert_eq!(wait_for_done(&sid).new_offsets, vec![0, 6]);
    assert!(matches!(
        viewer().search_poll(&sid, 0).unwrap().status,
        SearchStatus::Idle
    ));

    // A text search takes the session's one search slot; the byte poll goes idle.
    let mode = SearchMode {
        use_regex: false,
        case_sensitive: true,
    };
    viewer().search_start(&sid, "hello".to_string(), mode).unwrap();
    assert!(matches!(
        viewer().byte_search_poll(&sid, 0).unwrap().status,
        SearchStatus::Idle
    ));

    viewer().close_session(&sid).unwrap();
}

#[test]
fn a_canceled_byte_search_reports_cancelled() {
    let dir = create_test_dir("byte_search_cancel");
    let file = dir.join("big.bin");
    std::fs::write(&file, vec![0u8; 4 * 1024 * 1024]).unwrap();
    let sid = viewer()
        .open_session(&app_path_of_native(&file), &root_volume_id())
        .unwrap()
        .session_id;

    // Parked before its scan, so the cancel lands on a running search.
    session::test_gate::SEARCH_PRE_SCAN.arm();
    viewer().byte_search_start(&sid, hex("DE AD BE EF")).unwrap();
    session::test_gate::SEARCH_PRE_SCAN.wait_until_reached(Duration::from_secs(5));
    viewer().search_cancel(&sid).unwrap();
    session::test_gate::SEARCH_PRE_SCAN.release();

    wait_until(Duration::from_secs(5), "the byte search to report Cancelled", || {
        let poll = viewer().byte_search_poll(&sid, 0).expect("byte search poll");
        assert!(matches!(poll.status, SearchStatus::Running | SearchStatus::Cancelled));
        matches!(poll.status, SearchStatus::Cancelled)
    });
    assert!(viewer().byte_search_poll(&sid, 0).unwrap().bytes_scanned < 4 * 1024 * 1024);

    viewer().close_session(&sid).unwrap();
}

#[test]
fn the_match_limit_stops_the_search_and_says_so() {
    let dir = create_test_dir("byte_search_limit");
    let file = dir.join("zeros.bin");
    // Neither of the two 1 MiB reads reaches the limit alone.
    let mut content = vec![1u8; 2 * 1024 * 1024];
    content[..MAX_BYTE_SEARCH_MATCHES * 2 / 3].fill(0);
    content[1024 * 1024..][..MAX_BYTE_SEARCH_MATCHES * 2 / 3].fill(0);
    std::fs::write(&file, content).unwrap();
    let sid = viewer()
        .open_session(&app_path_of_native(&file), &root_volume_id())
        .unwrap()
        .session_id;

    viewer().byte_search_start(&sid, hex("00")).unwrap();
    let poll = wait_for_done(&sid);
    assert_eq!(poll.total_match_count, MAX_BYTE_SEARCH_MATCHES);
    assert_eq!(poll.new_offsets.len(), MAX_BYTE_SEARCH_MATCHES);
    assert!(poll.match_limit_reached);

    viewer().close_session(&sid).unwrap();
}
