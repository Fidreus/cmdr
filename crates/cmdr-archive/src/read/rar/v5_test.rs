//! The RAR 5 header parser on hand-built headers: one test per header and
//! extra-record shape the fixtures don't pin field by field.

use super::super::test_builder::{File, file_header, frame, record, vint};
use super::*;

fn parsed(bytes: &[u8]) -> Header {
    match read_header(bytes).expect("parses") {
        Step::Done(header) => header,
        Step::Need(n) => panic!("a complete header asked for more (need: {n})"),
    }
}

fn parsed_file(bytes: &[u8]) -> FileHeader {
    match parsed(bytes).body {
        Body::File(file) => *file,
        _ => panic!("not a file header"),
    }
}

#[test]
fn asks_for_the_rest_of_a_partial_header() {
    let header = file_header(&File::stored("notes.txt", b"x"));
    assert!(matches!(read_header(&header[..3]), Ok(Step::Need(HEADER_PREFIX_LEN))));
    assert!(matches!(read_header(&header[..10]), Ok(Step::Need(n)) if n == header.len()));
}

#[test]
fn a_main_header_reads_its_volume_fields() {
    let header = parsed(&frame(&[1, 0, 0x3, 2]));
    let Body::Main(main) = header.body else {
        panic!("not a main header");
    };
    assert!(main.volume);
    assert_eq!(main.volume_number, Some(2));
}

#[test]
fn a_file_header_reads_its_fields() {
    let mut file = File::stored("docs/notes.txt", b"test_user_1");
    file.mode = 0o100_755;
    let parsed = parsed_file(&file_header(&file));
    assert_eq!(parsed.name, b"docs/notes.txt");
    assert!(!parsed.is_dir);
    assert_eq!(parsed.unpacked_size, Some(11));
    assert_eq!(parsed.attributes, 0o100_755);
    assert_eq!(parsed.mtime, Some(1_704_161_045));
    assert_eq!(parsed.checksums.crc32, Some(crc32fast::hash(b"test_user_1")));
    assert_eq!(parsed.compression.method(), 0);
    assert_eq!(parsed.host_os, HostOs::Unix);
}

#[test]
fn the_time_record_wins_over_the_header_mtime_in_either_format() {
    // Unix seconds plus nanoseconds.
    let mut unix = vint(0x1 | 0x2 | 0x10);
    unix.extend(1_700_000_000u32.to_le_bytes());
    unix.extend(999_999_999u32.to_le_bytes());
    let mut file = File::stored("a.txt", b"");
    file.extra = record(0x03, &unix);
    assert_eq!(parsed_file(&file_header(&file)).mtime, Some(1_700_000_000));

    // Windows FILETIME: 100 ns ticks since 1601.
    let mut windows = vint(0x2);
    let ticks = (1_700_000_000u64 + 11_644_473_600) * 10_000_000 + 1;
    windows.extend(ticks.to_le_bytes());
    let mut file = File::stored("a.txt", b"");
    file.extra = record(0x03, &windows);
    assert_eq!(parsed_file(&file_header(&file)).mtime, Some(1_700_000_000));
}

#[test]
fn the_hash_and_redirection_records_are_read() {
    let mut hash = vint(0);
    hash.extend([7u8; 32]);
    let mut link = vint(4);
    link.extend(vint(0));
    link.extend(vint(8));
    link.extend(b"aaaa.txt");
    let mut file = File::stored("hard.txt", b"");
    file.extra = [record(0x02, &hash), record(0x05, &link)].concat();
    let parsed = parsed_file(&file_header(&file));
    assert_eq!(parsed.checksums.blake2sp, Some([7u8; 32]));
    let redirection = parsed.redirection.expect("redirection");
    assert_eq!(redirection.kind, RedirectionKind::HardLink);
    assert_eq!(redirection.target, b"aaaa.txt");
}

#[test]
fn an_unknown_extra_record_is_skipped_and_the_encryption_record_kept() {
    let mut encryption = vint(0);
    encryption.extend(vint(0x1));
    encryption.push(15);
    encryption.extend([1u8; 16]);
    encryption.extend([2u8; 16]);
    encryption.extend([3u8; 12]);
    let mut file = File::stored("secret.txt", b"");
    file.extra = [record(0x7f, b"future"), record(0x01, &encryption)].concat();
    let parsed = parsed_file(&file_header(&file));
    let found = parsed.encryption.expect("encryption record");
    assert_eq!(
        (found.kdf_count, found.salt, found.iv, found.check),
        (15, [1; 16], [2; 16], Some([3; 12]))
    );
}

#[test]
fn a_name_longer_than_its_header_is_corrupt() {
    let mut body = vec![2, 0];
    body.extend(vint(0)); // file flags
    body.extend(vint(0)); // unpacked size
    body.extend(vint(0)); // attributes
    body.extend(vint(0)); // compression info
    body.extend(vint(1)); // host OS
    body.extend(vint(200)); // name length, past the header
    body.extend(b"short");
    assert!(matches!(read_header(&frame(&body)), Err(ArchiveError::Corrupt(_))));
}

#[test]
fn an_extra_area_as_long_as_the_header_is_corrupt() {
    // Flags say an extra area is present, and its size swallows the fixed fields.
    let mut body = vec![1, 0x1];
    body.extend(vint(4));
    body.push(0);
    assert!(matches!(read_header(&frame(&body)), Err(ArchiveError::Corrupt(_))));
}

#[test]
fn mapped_unix_name_bytes_come_back_as_bytes() {
    // `caf\xe9.txt` from a Latin-1 Unix name: 0xE9 mapped to U+E0E9, plus the
    // U+FFFE marker. The byte isn't UTF-8 on its own, so it decodes lossily.
    let stored = "caf\u{E0E9}\u{FFFE}.txt";
    assert_eq!(decode_name(stored.as_bytes()), "caf\u{FFFD}.txt");
    // Mapped bytes that form UTF-8 together decode to their character.
    let stored = "\u{FFFE}\u{E0C3}\u{E0A9}t\u{E0C3}\u{E0A9}.txt";
    assert_eq!(decode_name(stored.as_bytes()), "été.txt");
    // Without the marker, the private-use characters are just characters.
    assert_eq!(decode_name("\u{E0E9}.txt".as_bytes()), "\u{E0E9}.txt");
}
