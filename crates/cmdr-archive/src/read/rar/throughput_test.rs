//! The decode-throughput measurement behind `docs/notes/rar-decode-throughput-2026-11-28.md`:
//! a whole-archive one-pass extract into nothing (decode and checksum only, no
//! writes), timed. Ignored, since it needs a corpus that isn't checked in; run it
//! in release with the archive named in `CMDR_RAR_THROUGHPUT`:
//!
//! `CMDR_RAR_THROUGHPUT=/path/x.rar cargo nextest run --release -p cmdr-archive rar_throughput --run-ignored all --no-capture`

use std::sync::Arc;

use cmdr_fs::rt::{Runtime, now, since};

use super::super::format::ArchiveFormat;
use super::super::index::ArchiveIndex;
use super::super::source::{ArchiveByteSource, LocalFileSource};

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "needs a corpus archive named in CMDR_RAR_THROUGHPUT; run in release"]
#[expect(
    clippy::print_stdout,
    reason = "a hand-run measurement: its one printed line is the result"
)]
async fn rar_throughput() {
    // A native path, as the shell handed it over.
    let path: std::path::PathBuf = std::env::var_os("CMDR_RAR_THROUGHPUT")
        .expect("CMDR_RAR_THROUGHPUT names an archive")
        .into();
    let source: Arc<dyn ArchiveByteSource> = Arc::new(LocalFileSource::open(&path).expect("open the archive"));
    let index = ArchiveIndex::parse(Arc::clone(&source), ArchiveFormat::Rar, None).expect("parse");
    let start = now();
    let mut extract = index.open_subtree_extract("", source, None, &Runtime::current());
    let (mut files, mut bytes) = (0u64, 0u64);
    while extract.next_member().await.expect("member").is_some() {
        files += 1;
        while let Some(chunk) = extract.next_chunk().await.expect("chunk") {
            bytes += chunk.len() as u64;
        }
    }
    let secs = since(start).as_secs_f64();
    println!(
        "{}: members {files}, unpacked bytes {bytes}, seconds {secs:.2}, MB/s {:.1}",
        path.display(),
        bytes as f64 / secs / 1e6
    );
}
