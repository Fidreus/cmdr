//! How a remote archive's entry read reaches its parent: through ONE held
//! handle (`open_random_reader`) per source, in read-ahead windows that grow
//! while the decoder reads on, closed when the entry ends or the stream is
//! dropped. A parent without held handles gets the same windows by range.

use cmdr_fs::app_path;
use std::sync::Arc;
use std::time::Duration;

use super::remote_source::MAX_READ_AHEAD;
use super::*;
use crate::test_fixtures::{build_zip, stored};
use crate::testing::at;
use cmdr_fs::testing::wait_until_async;
use cmdr_fs::volume::{InMemoryVolume, Volume, VolumeError};

const MIB: usize = 1024 * 1024;

/// `len` bytes that aren't one repeated value, so a misplaced window shows.
fn patterned(len: usize) -> Vec<u8> {
    (0..len).map(|i| (i % 251) as u8).collect()
}

/// A zip holding one STORED entry `big.bin` of `len` bytes (stored, so the
/// bytes read from the parent are the entry's own), on a remote parent.
async fn remote_with(parent: InMemoryVolume, len: usize) -> (Arc<InMemoryVolume>, ArchiveVolume, Vec<u8>) {
    let content = patterned(len);
    let parent = Arc::new(parent);
    let archive_path = app_path!("/remote/archive.zip");
    parent
        .create_file(archive_path, &build_zip(&[stored("big.bin", content.clone())]))
        .await
        .expect("load the zip into the parent");
    let volume = ArchiveVolume::new_at(
        Arc::clone(&parent) as Arc<dyn Volume>,
        archive_path.to_owned(),
        ArchiveFormat::Zip,
        VolumeHost::detached(),
    );
    (parent, volume, content)
}

async fn read_all(volume: &ArchiveVolume) -> Result<Vec<u8>, VolumeError> {
    let mut stream = volume.open_read_stream(&at(volume.root(), "big.bin")).await?;
    let mut out = Vec::new();
    while let Some(chunk) = stream.next_chunk().await {
        out.extend_from_slice(&chunk?);
    }
    Ok(out)
}

fn lens(reads: &[(u64, usize)]) -> Vec<usize> {
    reads.iter().map(|&(_, len)| len).collect()
}

#[tokio::test]
async fn a_remote_entry_reads_through_one_held_handle_in_growing_windows_and_closes_it() {
    let (parent, volume, content) = remote_with(InMemoryVolume::new("remote").with_random_readers(), 12 * MIB).await;

    assert_eq!(read_all(&volume).await.expect("read"), content);

    let log = parent.random_reader_log();
    assert_eq!(log.opened, 1, "the parse and the entry share one handle");
    assert_eq!(log.closed, 1, "closed at the entry's end, not left to a drop");
    assert!(parent.read_range_log().is_empty(), "nothing went by range");
    // The tail read for the parse, then 256 KiB (the decoder's own ask at a
    // seek), then windows doubling up to the cap: about 8 reads for 12 MiB,
    // where the decoder asked ~50 times.
    let sizes = lens(&log.reads);
    assert!(sizes.len() <= 9, "{} reads: {sizes:?}", sizes.len());
    assert!(sizes.iter().all(|&len| len <= MAX_READ_AHEAD), "{sizes:?}");
    assert!(sizes.contains(&MAX_READ_AHEAD), "the window reaches its cap: {sizes:?}");
    // Strictly forward through the entry: no byte asked twice.
    let entry_reads: Vec<_> = log.reads[1..].to_vec();
    for pair in entry_reads.windows(2) {
        assert_eq!(pair[0].0 + pair[0].1 as u64, pair[1].0, "{entry_reads:?}");
    }
}

#[tokio::test]
async fn a_parent_without_held_handles_reads_the_same_windows_by_range() {
    let (parent, volume, content) = remote_with(InMemoryVolume::new("remote"), 12 * MIB).await;

    assert_eq!(read_all(&volume).await.expect("read"), content);

    assert_eq!(parent.random_reader_log().opened, 0);
    let sizes = lens(&parent.read_range_log());
    assert!(sizes.len() <= 9, "{} reads: {sizes:?}", sizes.len());
    assert!(sizes.contains(&MAX_READ_AHEAD), "{sizes:?}");
}

#[tokio::test]
async fn a_small_entry_fetches_little_past_its_end() {
    // A small entry near the start of a big archive: the ramp keeps the read
    // past its end (the decoder always asks a full buffer) from pulling a full
    // window of bytes nobody wants.
    let parent = Arc::new(InMemoryVolume::new("remote").with_random_readers());
    let archive_path = app_path!("/remote/archive.zip");
    let zip = build_zip(&[
        stored("small.txt", patterned(300_000)),
        stored("big.bin", patterned(12 * MIB)),
    ]);
    parent.create_file(archive_path, &zip).await.expect("load");
    let volume = ArchiveVolume::new_at(
        Arc::clone(&parent) as Arc<dyn Volume>,
        archive_path.to_owned(),
        ArchiveFormat::Zip,
        VolumeHost::detached(),
    );
    let mut stream = volume
        .open_read_stream(&at(volume.root(), "small.txt"))
        .await
        .expect("open");
    let mut read = 0;
    while let Some(chunk) = stream.next_chunk().await {
        read += chunk.expect("chunk").len();
    }
    assert_eq!(read, 300_000);
    let fetched: usize = lens(&parent.random_reader_log().reads).iter().sum();
    assert!(fetched < 2 * MIB, "a 300 KB entry fetched a byte count of {fetched}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_dropped_remote_stream_stops_reading_and_closes_its_handle() {
    let (parent, volume, _) = remote_with(InMemoryVolume::new("remote").with_random_readers(), 32 * MIB).await;

    let mut stream = volume
        .open_read_stream(&at(volume.root(), "big.bin"))
        .await
        .expect("open");
    stream.next_chunk().await.expect("a first chunk").expect("chunk");
    drop(stream);

    wait_until_async(Duration::from_secs(10), "the dropped stream's handle closes", || {
        let log = parent.random_reader_log();
        log.opened == 1 && log.closed == 1
    })
    .await;
    let fetched: usize = lens(&parent.random_reader_log().reads).iter().sum();
    assert!(
        fetched < 12 * MIB,
        "the producer stopped within a window or two: fetched {fetched} of 32 MiB"
    );
}
