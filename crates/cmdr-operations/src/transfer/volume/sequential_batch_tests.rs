//! What the batch hands out and when it steps aside: each file once, in archive
//! order from one pass; a retry, a file the pass went by, and an unbatched path
//! all read the usual way.

use std::collections::HashMap;
use std::io::Write;

use cmdr_archive::{ArchiveFormat, ArchiveVolume, TarCodec};
use cmdr_fs::testing::TestDir;
use cmdr_fs::volume::host::VolumeHost;
use cmdr_fs::volume::{InMemoryVolume, Volume, VolumeReadStream};

use super::*;

/// An archive volume over a `.tar.gz` of `a.txt`, `b.txt`, `c.txt` (in that
/// order), the batch over all three, and the paths.
fn batch() -> (TestDir, Arc<SequentialBatch>, Vec<AppPathBuf>) {
    let mut builder = ::tar::Builder::new(Vec::new());
    for (name, data) in [("a.txt", b"alpha"), ("b.txt", b"bravo"), ("c.txt", b"charl")] {
        let mut header = ::tar::Header::new_ustar();
        header.set_size(data.len() as u64);
        header.set_mode(0o644);
        header.set_cksum();
        builder.append_data(&mut header, name, &data[..]).expect("append");
    }
    let mut gz = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::default());
    gz.write_all(&builder.into_inner().expect("tar")).expect("gzip");
    let dir = TestDir::new("seq-batch-unit");
    let archive = dir.join("set.tar.gz");
    std::fs::write(&archive, gz.finish().expect("gzip")).expect("write");
    let volume: Arc<dyn Volume> = Arc::new(ArchiveVolume::new(
        Arc::new(InMemoryVolume::new("parent").with_local_fs_access()),
        archive.clone(),
        ArchiveFormat::Tar(TarCodec::Gzip),
        VolumeHost::detached(),
    ));
    let paths: Vec<AppPathBuf> = ["a.txt", "b.txt", "c.txt"]
        .iter()
        .map(|name| crate::testing::app_path_of(&archive.join(name)))
        .collect();
    let hints: HashMap<AppPathBuf, SourceHint> = paths
        .iter()
        .map(|path| {
            // allowed-hand-rolled-fixture: the batch reads only `is_directory` and `size`; the copy-level cells take real hints.
            let hint = SourceHint {
                is_directory: false,
                size: Some(5),
                modified_at: None,
                created_at: None,
            };
            (path.clone(), hint)
        })
        .collect();
    let batch = SequentialBatch::for_sources(&volume, &paths, &hints).expect("three files batch");
    (dir, batch, paths)
}

async fn drain(mut stream: Box<dyn VolumeReadStream>) -> Vec<u8> {
    let mut out = Vec::new();
    while let Some(chunk) = stream.next_chunk().await {
        out.extend_from_slice(&chunk.expect("chunk"));
    }
    out
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn each_file_comes_once_from_the_pass_and_a_retry_reads_alone() {
    let (_dir, batch, paths) = batch();
    for (path, want) in paths.iter().zip([b"alpha", b"bravo", b"charl"]) {
        let stream = batch.take(path).await.expect("from the pass");
        assert_eq!(drain(stream).await, want);
    }
    assert!(batch.take(&paths[1]).await.is_none(), "a retry reads the usual way");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_file_the_pass_went_by_reads_alone() {
    let (_dir, batch, paths) = batch();
    let c = batch.take(&paths[2]).await.expect("c from the pass");
    assert_eq!(drain(c).await, b"charl");
    assert!(batch.take(&paths[0]).await.is_none(), "a came before c: read alone");
}

#[test]
fn fewer_than_two_known_files_form_no_batch() {
    let volume: Arc<dyn Volume> = Arc::new(InMemoryVolume::new("plain"));
    let path = crate::testing::app_path_of(std::path::Path::new("/x.txt"));
    // allowed-hand-rolled-fixture: the batch reads only `is_directory` and `size`; the copy-level cells take real hints.
    let hint = SourceHint {
        is_directory: false,
        size: Some(1),
        modified_at: None,
        created_at: None,
    };
    let hints = HashMap::from([(path.clone(), hint)]);
    assert!(SequentialBatch::for_sources(&volume, &[path.clone(), path], &hints).is_none());
}
