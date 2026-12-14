//! The self-extracting RAR probe and its source shift: a fake PE stub with a RAR
//! appended is found and browsed, and every near miss (no marker, a fake marker, a
//! signature past the bound, a truncated archive) stays a plain file. All bytes are
//! built here, obviously fake.

use std::cell::Cell;
use std::sync::Arc;
use std::sync::Mutex;

use cmdr_fs::testing::AppTestDir;
use cmdr_fs::volume::host::VolumeHost;
use cmdr_fs::volume::{InMemoryVolume, Volume};

use super::*;
use crate::ArchiveVolume;
use crate::boundary::{RAR4_SIGNATURE, RAR5_SIGNATURE};
use crate::read::BytesSource;
use crate::test_fixtures::build_stored_rar;
use crate::testing::at;

/// A fake Windows stub: the `MZ` magic, then filler that says what it is.
fn fake_stub(len: usize) -> Vec<u8> {
    let mut stub = b"MZ".to_vec();
    stub.extend(b"FAKE-SFX-STUB-NOT-A-REAL-PROGRAM ".iter().cycle().take(len - 2));
    stub
}

fn fake_rar() -> Vec<u8> {
    build_stored_rar(&[
        ("notes.txt", b"fake notes for a fake installer"),
        ("docs/readme.txt", b"fake readme"),
    ])
}

fn sfx(stub_len: usize) -> Vec<u8> {
    let mut bytes = fake_stub(stub_len);
    bytes.extend(fake_rar());
    bytes
}

fn source(bytes: Vec<u8>) -> Arc<dyn ArchiveByteSource> {
    Arc::new(BytesSource::new(bytes))
}

#[test]
fn finds_the_archive_behind_a_stub() {
    assert_eq!(find_sfx_offset(&source(sfx(4096)), "setup.exe"), Some(4096));
}

#[test]
fn a_plain_exe_holds_no_archive() {
    assert_eq!(find_sfx_offset(&source(fake_stub(10_000)), "setup.exe"), None);
}

#[test]
fn a_fake_marker_without_a_valid_archive_never_routes() {
    for signature in [RAR5_SIGNATURE, RAR4_SIGNATURE] {
        let mut bytes = fake_stub(2048);
        bytes.extend(signature);
        bytes.extend(b"this is not an archive header, just filler bytes");
        assert_eq!(find_sfx_offset(&source(bytes), "setup.exe"), None);
    }
}

#[test]
fn a_fake_marker_before_the_real_archive_is_skipped() {
    let mut bytes = fake_stub(1000);
    bytes.extend(RAR4_SIGNATURE);
    bytes.extend(b"junk");
    let real = bytes.len() as u64;
    bytes.extend(fake_rar());
    assert_eq!(find_sfx_offset(&source(bytes), "setup.exe"), Some(real));
}

#[test]
fn a_truncated_archive_stays_a_plain_file() {
    let mut bytes = sfx(4096);
    bytes.truncate(4096 + 20);
    assert_eq!(find_sfx_offset(&source(bytes), "setup.exe"), None);
}

#[test]
fn the_signature_must_start_within_the_scan_limit() {
    let limit = SFX_SCAN_LIMIT as usize;
    // The last start the bound allows is found, the first one past it is not.
    assert_eq!(
        find_sfx_offset(&source(sfx(limit - 1)), "setup.exe"),
        Some(SFX_SCAN_LIMIT - 1)
    );
    assert_eq!(find_sfx_offset(&source(sfx(limit)), "setup.exe"), None);
    assert_eq!(find_sfx_offset(&source(sfx(limit + 4096)), "setup.exe"), None);
}

/// A source that records every read it is asked for.
struct Recording {
    bytes: Vec<u8>,
    reads: Mutex<Vec<(u64, usize)>>,
}

impl ArchiveByteSource for Recording {
    fn size(&self) -> u64 {
        self.bytes.len() as u64
    }
    fn read_at(&self, offset: u64, buf: &mut [u8]) -> io::Result<usize> {
        self.reads.lock().expect("lock").push((offset, buf.len()));
        let start = usize::try_from(offset).unwrap_or(usize::MAX).min(self.bytes.len());
        let end = (start + buf.len()).min(self.bytes.len());
        buf[..end - start].copy_from_slice(&self.bytes[start..end]);
        Ok(end - start)
    }
}

#[test]
fn a_plain_exe_costs_one_read_no_further_than_the_bound() {
    let recording = Recording {
        bytes: fake_stub(8 * 1024 * 1024),
        reads: Default::default(),
    };
    let window = read_window(&recording).expect("window");
    assert!(signature_offsets(&window).is_empty());
    let reads = recording.reads.lock().expect("lock");
    assert_eq!(&*reads, &[(0, (SFX_SCAN_LIMIT + 8) as usize)], "one request, bounded");
}

fn never_known() -> KnownVerdict {
    Arc::new(|_, _| None)
}

#[test]
fn a_verdict_the_host_knows_is_used_without_opening_the_file() {
    let opens = Cell::new(0);
    let open = || -> io::Result<Arc<dyn ArchiveByteSource>> {
        opens.set(opens.get() + 1);
        Ok(source(sfx(4096)))
    };
    let known: KnownVerdict = Arc::new(|size, mtime| (size == 77 && mtime == Some(7)).then_some(Some(4096)));
    let hit = sniff(77, Some(7), "setup.exe", &known, &open).expect("sniff");
    assert_eq!((hit.offset, hit.cached, hit.bytes_read), (Some(4096), true, 0));
    assert_eq!(opens.get(), 0, "a known verdict reads nothing");

    // A replaced file (other mtime) is not known: it is read, and the facts come back for the host's key.
    let miss = sniff(77, Some(8), "setup.exe", &known, &open).expect("sniff");
    assert_eq!((miss.offset, miss.cached), (Some(4096), false));
    assert_eq!((miss.size, miss.mtime_nanos), (77, Some(8)));
    assert!(miss.bytes_read >= 4096, "counted what it read: {}", miss.bytes_read);
    assert_eq!(opens.get(), 1);
}

#[test]
fn a_plain_file_is_a_real_verdict_too() {
    let open = || -> io::Result<Arc<dyn ArchiveByteSource>> { Ok(source(fake_stub(5000))) };
    let sniffed = sniff(5000, None, "plain.exe", &never_known(), &open).expect("sniff");
    assert_eq!((sniffed.offset, sniffed.cached), (None, false));
}

#[test]
fn a_file_that_cannot_be_opened_is_undecided() {
    let open = || -> io::Result<Arc<dyn ArchiveByteSource>> { Err(io::ErrorKind::PermissionDenied.into()) };
    assert_eq!(sniff(1, None, "x.exe", &never_known(), &open), None);
}

#[test]
fn the_offset_source_presents_the_archive_from_zero_and_opens_no_siblings() {
    let shifted = OffsetSource::new(source(sfx(100)), 100);
    assert_eq!(shifted.size(), fake_rar().len() as u64);
    let mut head = [0u8; 8];
    assert_eq!(shifted.read_at(0, &mut head).expect("read"), 8);
    assert_eq!(&head, RAR5_SIGNATURE);
    assert!(shifted.sibling("anything.r00").expect("sibling").is_none());
    assert_eq!(shifted.read_at(u64::MAX, &mut head).expect("read"), 0);
}

fn exe_volume(parent: Arc<dyn Volume>, path: &cmdr_fs::app_path::AppPath) -> ArchiveVolume {
    ArchiveVolume::new_at(parent, path.to_owned(), ArchiveFormat::Rar, VolumeHost::detached())
}

async fn root_and_note(volume: &ArchiveVolume) -> (Vec<String>, Vec<u8>) {
    let names = volume
        .list_directory(&at(volume.root(), ""), None)
        .await
        .expect("list")
        .iter()
        .map(|entry| entry.name.wire().into_owned())
        .collect();
    let mut stream = volume
        .open_read_stream(&at(volume.root(), "notes.txt"))
        .await
        .expect("open");
    let mut bytes = Vec::new();
    while let Some(chunk) = stream.next_chunk().await {
        bytes.extend_from_slice(&chunk.expect("chunk"));
    }
    (names, bytes)
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_local_exe_is_probed_then_browsed_read_only() {
    let dir = AppTestDir::new("archive-sfx-local");
    std::fs::write(dir.native().join("setup.exe"), sfx(4096)).expect("write");
    let exe = at(dir.app_path(), "setup.exe");
    let parent: Arc<dyn Volume> = Arc::new(InMemoryVolume::new("parent").with_local_fs_access());

    let offset = exe_volume(Arc::clone(&parent), &exe)
        .sniff_sfx_offset(never_known())
        .await;
    assert_eq!(offset.and_then(|s| s.offset), Some(4096));

    let volume = exe_volume(parent, &exe).with_sfx_offset(4096);
    let (names, notes) = root_and_note(&volume).await;
    assert_eq!(names, ["docs", "notes.txt"]);
    assert_eq!(notes, b"fake notes for a fake installer");
    // Read-only like every RAR: a write is refused at this layer.
    assert!(volume.create_directory_all(&at(volume.root(), "new")).await.is_err());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_plain_local_exe_answers_no_offset() {
    let dir = AppTestDir::new("archive-sfx-plain");
    std::fs::write(dir.native().join("plain.exe"), fake_stub(9000)).expect("write");
    let exe = at(dir.app_path(), "plain.exe");
    let parent: Arc<dyn Volume> = Arc::new(InMemoryVolume::new("parent").with_local_fs_access());
    let sniffed = exe_volume(parent, &exe)
        .sniff_sfx_offset(never_known())
        .await
        .expect("sniffed");
    assert_eq!(sniffed.offset, None);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_remote_exe_is_probed_and_browsed_through_the_parent() {
    let remote = Arc::new(InMemoryVolume::new("remote"));
    let exe = cmdr_fs::app_path!("/remote/setup.exe");
    let bytes = sfx(3000);
    remote.create_file(exe, &bytes).await.expect("load");
    let parent: Arc<dyn Volume> = Arc::clone(&remote) as Arc<dyn Volume>;

    let sniffed = exe_volume(Arc::clone(&parent), exe)
        .sniff_sfx_offset(never_known())
        .await
        .expect("sniffed");
    assert_eq!(sniffed.offset, Some(3000));
    // The probe window is ONE request for the front of the file.
    assert_eq!(remote.read_range_log().first(), Some(&(0, bytes.len())));

    let volume = exe_volume(parent, exe).with_sfx_offset(3000);
    let (names, notes) = root_and_note(&volume).await;
    assert_eq!(names, ["docs", "notes.txt"]);
    assert_eq!(notes, b"fake notes for a fake installer");
}
