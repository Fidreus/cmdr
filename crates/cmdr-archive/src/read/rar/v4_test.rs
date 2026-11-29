//! The RAR 4 block parser on hand-built blocks: one test per block type and
//! field shape the fixtures don't pin field by field, plus the name decoders.

use super::super::test_builder::{DOS_TIME_2024, File4, block4, file4_header};
use super::*;

fn parsed(bytes: &[u8]) -> Block {
    match read_block(bytes).expect("parses") {
        Step::Done(block) => block,
        Step::Need(n) => panic!("a complete block asked for more (need: {n})"),
    }
}

fn file(bytes: &[u8]) -> FileHeader {
    match parsed(bytes).body {
        Body::File(file) => *file,
        _ => panic!("not a file header"),
    }
}

fn is_corrupt<T>(result: Result<T, ArchiveError>) -> bool {
    matches!(result, Err(ArchiveError::Corrupt(_)))
}

#[test]
fn a_block_asks_for_its_prefix_then_its_whole_size() {
    let header = file4_header(&File4::stored("notes.txt", b"test_user_1"));
    assert!(matches!(read_block(&header[..3]), Ok(Step::Need(BLOCK_PREFIX_LEN))));
    assert!(matches!(read_block(&header[..10]), Ok(Step::Need(n)) if n == header.len()));
    let block = parsed(&header);
    assert_eq!((block.len, block.data_size), (header.len(), 11));
}

#[test]
fn a_head_size_below_seven_is_corrupt() {
    for size in 0u16..7 {
        let mut block = block4(0x7b, 0, &[]);
        block[5..7].copy_from_slice(&size.to_le_bytes());
        assert!(is_corrupt(read_block(&block)), "HEAD_SIZE {size}");
    }
}

#[test]
fn a_header_crc_mismatch_is_corrupt() {
    for kind in [0x73, 0x74, 0x7a, 0x7b] {
        let body: &[u8] = match kind {
            0x73 => &[0; 6],
            0x7b => &[],
            _ => &file4_header(&File4::stored("notes.txt", b"x"))[7..],
        };
        let mut block = block4(kind, 0x8000, body);
        block[0] ^= 0x01;
        assert!(is_corrupt(read_block(&block)), "block type {kind:#x}");
    }
}

#[test]
fn the_main_header_reads_its_flags_and_the_encryption_version_byte() {
    // Volume, first volume, encrypted headers, plus `MHD_ENCRYPTVER`'s byte.
    let block = block4(0x73, 0x0001 | 0x0100 | 0x0080 | 0x0200, &[0, 0, 0, 0, 0, 0, 36]);
    let Body::Main(main) = parsed(&block).body else {
        panic!("not a main header");
    };
    assert!(main.volume && main.first_volume && main.encrypted_headers);
    // Without the byte `MHD_ENCRYPTVER` promises, the header is short.
    assert!(is_corrupt(read_block(&block4(0x73, 0x0200, &[0; 6]))));
}

#[test]
fn old_blocks_skip_by_their_added_size_and_sub_blocks_never_list() {
    let mut body = 40u32.to_le_bytes().to_vec();
    body.extend([0; 4]);
    let old = parsed(&block4(0x77, 0x8000, &body));
    assert!(matches!(old.body, Body::Skipped));
    assert_eq!(old.data_size, 40);

    let sub = file4_header(&File4::stored("CMT", b"a comment"));
    let sub = block4(0x7a, 0x8000, &sub[7..]);
    let block = parsed(&sub);
    assert!(matches!(block.body, Body::Service));
    assert_eq!(block.data_size, 9);
}

#[test]
fn a_file_header_reads_its_fields() {
    let mut header = File4::stored("docs\\notes.txt", b"test_user_1");
    header.flags = 0x02 | 0x10;
    let file = file(&file4_header(&header));
    assert_eq!(file.name, "docs/notes.txt");
    assert_eq!(file.kind, FileKind::File);
    assert_eq!(file.unpacked_size, 11);
    assert_eq!(file.crc32, crc32fast::hash(b"test_user_1"));
    assert_eq!(file.mode, Some(0o644));
    assert!(file.stored && file.solid && file.split_after && !file.split_before);
    assert_eq!(file.encryption, None);
    assert_eq!(file.mtime, DateTime::new(2024, 1, 2, 2, 4, 4, 0).ok());
}

#[test]
fn large_sizes_combine_their_high_words() {
    let mut header = File4::stored("big.bin", b"");
    header.flags = 0x100;
    // `HIGH_PACK_SIZE` and `HIGH_UNP_SIZE` sit after `ATTR`, before the name.
    let plain = file4_header(&header);
    let name_at = plain.len() - header.name.len();
    let mut body = plain[7..name_at].to_vec();
    body.extend(2u32.to_le_bytes());
    body.extend(3u32.to_le_bytes());
    body.extend(header.name);
    let block = parsed(&block4(0x74, 0x8000 | 0x100, &body));
    assert_eq!(block.data_size, 2 << 32);
    let Body::File(file) = block.body else { panic!("file") };
    assert_eq!(file.unpacked_size, 3 << 32);
}

#[test]
fn a_name_or_salt_overrunning_its_header_is_corrupt() {
    let mut header = File4::stored("notes.txt", b"x");
    header.name = b"notes.txt\0\0";
    let mut block = file4_header(&header);
    // Claim a longer name than the header holds, keeping the CRC right.
    let name_size_at = 7 + 4 + 4 + 1 + 4 + 4 + 1 + 1;
    block[name_size_at..name_size_at + 2].copy_from_slice(&200u16.to_le_bytes());
    let block = block4(0x74, 0x8000, &block[7..]);
    assert!(is_corrupt(read_block(&block)));

    let mut salted = File4::stored("notes.txt", b"x");
    salted.flags = 0x04 | 0x400;
    salted.tail = vec![0; 5];
    assert!(is_corrupt(read_block(&file4_header(&salted))));
    salted.tail = vec![7; 8];
    assert_eq!(
        file(&file4_header(&salted)).encryption,
        Some(Encryption::Rar4 {
            salt: Some([7; 8]),
            unp_ver: 29
        })
    );
}

#[test]
fn the_extended_time_record_adds_its_odd_second() {
    let mut header = File4::stored("notes.txt", b"x");
    header.flags = 0x1000;
    // mtime present, plus one second, one precision byte; atime present with
    // its own DOS time and no precision bytes.
    header.tail = vec![0x80, 0xd1, 0x7f];
    header.tail.extend(DOS_TIME_2024.to_le_bytes());
    let file = file(&file4_header(&header));
    assert_eq!(file.mtime, DateTime::new(2024, 1, 2, 2, 4, 5, 0).ok());

    // An atime promised but cut off.
    header.tail = vec![0x80, 0x80];
    assert!(is_corrupt(read_block(&file4_header(&header))));
}

#[test]
fn directories_and_symlinks_by_flags_and_host() {
    let kind = |flags: u16, host_os: u8, attributes: u32| {
        let mut header = File4::stored("x", b"");
        (header.flags, header.host_os, header.attributes) = (flags, host_os, attributes);
        let file = file(&file4_header(&header));
        (file.kind, file.mode)
    };
    assert_eq!(kind(0xe0, 2, 0x10), (FileKind::Dir, None));
    assert_eq!(kind(0, 2, 0x10), (FileKind::Dir, None), "DOS directory attribute");
    assert_eq!(kind(0, 2, 0x20), (FileKind::File, None), "a Windows host has no mode");
    assert_eq!(kind(0, 3, 0o040_755), (FileKind::Dir, Some(0o755)));
    assert_eq!(kind(0, 3, 0o120_777), (FileKind::Symlink, Some(0o777)));
    // A Unix mode's group-write bit is 0x10: never the DOS directory bit.
    assert_eq!(kind(0, 3, 0o100_020), (FileKind::File, Some(0o020)));
    assert_eq!(kind(0, 3, 0o104_755), (FileKind::File, Some(0o755)), "setuid drops");
    assert_eq!(kind(0, 5, 0o040_755), (FileKind::File, None));
}

#[test]
fn names_decode_utf8_cp437_and_rars_unicode_encoding() {
    assert_eq!(decode_name(b"docs\\notes.txt", false), "docs\\notes.txt");
    assert_eq!(decode_name("café.txt".as_bytes(), false), "café.txt");
    // 0x82 is `é` in CP437, and not UTF-8 on its own.
    assert_eq!(decode_name(b"caf\x82.txt", false), "café.txt");
    // The Unicode flag with no zero byte: UTF-8 throughout.
    assert_eq!(decode_name("表.txt".as_bytes(), true), "表.txt");
    // OEM `ab`, then high byte 0x04; opcodes 1 (low byte + high: U+0434) and 0
    // (`b`).
    assert_eq!(decode_name(b"ab\0\x04\x40\x34\x62", true), "дb");
    // Opcode 2: a whole UTF-16 unit (U+8868, `表`), then a run (opcode 3)
    // copying the OEM name's bytes from that position on.
    assert_eq!(decode_name(b"?.txt\0\x00\xb0\x68\x88\x02", true), "表.txt");
    // A run with a correction byte shifts each OEM byte into the high page.
    assert_eq!(decode_name(b"\x30\x31\0\x04\xc0\x80\x04", true), "де");
}

#[test]
fn the_unicode_decoder_stays_inside_the_name_on_hostile_input() {
    // Endless opcode-3 runs over a short OEM name, and truncated input.
    let mut raw = b"ab\0\x00".to_vec();
    raw.extend([0xff, 0x7f].repeat(100));
    let name = decode_name(&raw, true);
    assert!(name.encode_utf16().count() <= raw.len());
    for cut in 0..raw.len() {
        let _ = decode_name(&raw[..cut], true);
    }
    // A run that reads past the OEM name ends quietly.
    assert_eq!(decode_name(b"a\0\x00\xc0\x05", true), "a");
}
