//! The lean append's end records: what `ZipEnd::read` trusts, and that
//! `write_end` writes what it reads back, ZIP64 included. Offsets past 4 GB
//! live in sparse files, so nothing large is written.

use std::fs::File;
use std::io::{Seek, SeekFrom, Write};

use super::*;

/// APFS and ext4 files are sparse already. An NTFS file isn't until it's flagged,
/// so a write past 4 GB there would zero-fill the gap (and time out on CI).
#[cfg(not(windows))]
fn mark_sparse(_file: &File) {}

#[cfg(windows)]
fn mark_sparse(file: &File) {
    use std::os::windows::io::AsRawHandle;
    use windows_sys::Win32::System::IO::DeviceIoControl;
    use windows_sys::Win32::System::Ioctl::FSCTL_SET_SPARSE;

    let mut returned = 0u32;
    // SAFETY: the handle is the open `file`'s, valid for this call; FSCTL_SET_SPARSE
    // takes no input buffer (it defaults to "set"), and no output buffer.
    let ok = unsafe {
        DeviceIoControl(
            file.as_raw_handle(),
            FSCTL_SET_SPARSE,
            std::ptr::null(),
            0,
            std::ptr::null_mut(),
            0,
            &mut returned,
            std::ptr::null_mut(),
        )
    };
    assert_ne!(ok, 0, "FSCTL_SET_SPARSE: {}", io::Error::last_os_error());
}

/// A sparse file holding a central directory's first signature at `start`,
/// `len` bytes long (its body zeros, which only the signature check reads),
/// then the end records `write_end` makes for it.
fn file_with_directory(dir: &Path, directory: &Directory, comment: &[u8], zip64: bool) -> File {
    let path = dir.join("end.zip");
    let mut file = OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(true)
        .open(path)
        .expect("create");
    mark_sparse(&file);
    file.set_len(directory.start + directory.len).expect("sparse length");
    if directory.entries > 0 {
        file.seek(SeekFrom::Start(directory.start)).expect("seek");
        file.write_all(&CENTRAL_HEADER_SIG.to_le_bytes()).expect("signature");
    }
    file.seek(SeekFrom::Start(directory.start + directory.len))
        .expect("seek");
    write_end(&mut file, directory, comment, zip64).expect("end records");
    file
}

fn read(file: &mut File) -> Option<ZipEnd> {
    ZipEnd::read(file).expect("the read itself works")
}

#[test]
fn a_classic_end_record_reads_back() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let directory = Directory {
        start: 1_000,
        len: 300,
        entries: 5,
    };
    let mut file = file_with_directory(tmp.path(), &directory, b"a comment", false);

    let end = read(&mut file).expect("an end record");

    assert_eq!((end.cd_start, end.cd_len, end.entries), (1_000, 300, 5));
    assert_eq!(end.comment, b"a comment");
    assert!(!end.zip64);
    assert_eq!(end.len, 1_000 + 300 + EOCD_LEN + 9);
}

/// Each field that reaches its classic maximum moves to the ZIP64 record, and
/// a value one short of it stays classic: the boundaries where a reader would
/// otherwise see a saturated count or offset as real.
#[test]
fn every_field_at_its_classic_limit_takes_zip64_records() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let cases = [
        (u64::from(u16::MAX) - 1, 100, 100, false),
        (u64::from(u16::MAX), 100, 100, true),
        (3, u64::from(u32::MAX) - 1, 100, false),
        (3, u64::from(u32::MAX), 100, true),
        (3, 100, u64::from(u32::MAX) - 1, false),
        (3, 100, u64::from(u32::MAX), true),
    ];
    for (entries, start, len, needs_zip64) in cases {
        let directory = Directory { start, len, entries };
        let mut file = file_with_directory(tmp.path(), &directory, b"", false);

        let end = read(&mut file).unwrap_or_else(|| panic!("an end record for {entries}/{start}/{len}"));

        assert_eq!((end.cd_start, end.cd_len, end.entries), (start, len, entries));
        assert_eq!(end.zip64, needs_zip64, "count {entries}, start {start}, length {len}");
    }
}

/// A pseudo-random sweep across both sides of every limit, offsets past 4 GB
/// included, each written and read back through a sparse file.
#[test]
fn end_records_round_trip_across_the_zip64_limits() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let mut seed: u64 = 0x2545_f491_4f6c_dd1d;
    let mut next = |bound: u64| {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        seed % bound
    };
    for _ in 0..64 {
        let directory = Directory {
            start: next(6 << 30),
            len: next(1 << 20) + 46,
            entries: next(200_000) + 1,
        };
        let comment: Vec<u8> = (0..next(40)).map(|i| i as u8).collect();
        let zip64 = next(4) == 0;
        let mut file = file_with_directory(tmp.path(), &directory, &comment, zip64);

        let end = read(&mut file).expect("an end record");

        assert_eq!(
            (end.cd_start, end.cd_len, end.entries),
            (directory.start, directory.len, directory.entries)
        );
        assert_eq!(end.comment, comment);
        let needs = directory.entries >= u64::from(u16::MAX)
            || directory.start >= u64::from(u32::MAX)
            || directory.len >= u64::from(u32::MAX);
        assert_eq!(end.zip64, zip64 || needs);
    }
}

/// A comment that itself holds a whole end record can't redirect the edit to
/// a directory that isn't there: the record found last fails the checks, so
/// the layout reads as untrusted and the edit takes the full rewrite.
#[test]
fn an_end_record_inside_the_comment_cant_redirect_the_read() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let mut comment = b"see ".to_vec();
    comment.extend_from_slice(&EOCD_SIG.to_le_bytes());
    comment.extend_from_slice(&[0u8; 18]);
    let directory = Directory {
        start: 64,
        len: 46,
        entries: 1,
    };
    let mut file = file_with_directory(tmp.path(), &directory, &comment, false);

    assert_eq!(read(&mut file), None);
}

/// A stray signature in the comment that doesn't end at the file's end is
/// passed over for the real record.
#[test]
fn a_stray_signature_inside_the_comment_is_passed_over() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let mut comment = b"see ".to_vec();
    comment.extend_from_slice(&EOCD_SIG.to_le_bytes());
    comment.extend_from_slice(b" and more");
    let directory = Directory {
        start: 64,
        len: 46,
        entries: 1,
    };
    let mut file = file_with_directory(tmp.path(), &directory, &comment, false);

    let end = read(&mut file).expect("an end record");

    assert_eq!((end.cd_start, end.entries), (64, 1));
    assert_eq!(end.comment, comment);
}

#[test]
fn layouts_the_append_doesnt_trust_read_as_none() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let directory = Directory {
        start: 64,
        len: 46,
        entries: 1,
    };

    // Bytes after the end record.
    let mut file = file_with_directory(tmp.path(), &directory, b"", false);
    file.seek(SeekFrom::End(0)).expect("seek");
    file.write_all(b"junk").expect("write");
    assert_eq!(read(&mut file), None, "trailing bytes");

    // A directory that doesn't end where the end record starts (offsets that
    // don't count a prepended stub).
    let mut file = file_with_directory(tmp.path(), &directory, b"", false);
    file.seek(SeekFrom::Start(64 + 46 + 16))
        .expect("seek to the offset field");
    file.write_all(&10u32.to_le_bytes()).expect("write");
    assert_eq!(read(&mut file), None, "a directory that isn't where it says");

    // No central header where the directory starts.
    let mut file = file_with_directory(tmp.path(), &directory, b"", false);
    file.seek(SeekFrom::Start(64)).expect("seek");
    file.write_all(b"nope").expect("write");
    assert_eq!(read(&mut file), None, "no central header at the start");

    // A multi-disk archive.
    let mut file = file_with_directory(tmp.path(), &directory, b"", false);
    file.seek(SeekFrom::Start(64 + 46 + 4)).expect("seek to the disk field");
    file.write_all(&1u16.to_le_bytes()).expect("write");
    assert_eq!(read(&mut file), None, "a multi-disk archive");

    // Too short to hold an end record at all.
    let mut file = File::create(tmp.path().join("tiny.zip")).expect("create");
    file.write_all(b"PK").expect("write");
    let mut file = File::open(tmp.path().join("tiny.zip")).expect("open");
    assert_eq!(read(&mut file), None, "a two-byte file");
}

/// A ZIP64 record with extensible data, a shape nothing in Cmdr writes back,
/// takes the full rewrite rather than being dropped.
#[test]
fn zip64_extensible_data_reads_as_none() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let directory = Directory {
        start: 64,
        len: 46,
        entries: 1,
    };
    let mut file = file_with_directory(tmp.path(), &directory, b"", true);
    let record_pos = 64 + 46;
    file.seek(SeekFrom::Start(record_pos + 4))
        .expect("seek to the record size");
    file.write_all(&(ZIP64_EOCD_BODY_LEN + 8).to_le_bytes()).expect("write");

    assert_eq!(read(&mut file), None);
}
