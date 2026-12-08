//! The sequential producers (7z and compressed tar) against what the tree
//! promises: a dropped reader stops the decode even while it's discarding a
//! prefix (which sends nothing), and a name stored twice serves the LATER entry,
//! the one the tree keeps, through a single read and a folder copy alike.

use std::sync::Arc;

use cmdr_fs::rt::Runtime;
use sevenz_rust2::{ArchiveEntry, ArchiveWriter, EncoderMethod};

use super::gated_source::{Gate, GatedSource, incompressible};
use super::{ArchiveByteSource, ArchiveError, ArchiveFormat, ArchiveIndex, BytesSource};

const MIB: usize = 1 << 20;

/// A 7z holding `files` uncompressed (the COPY coder), so its packed bytes track
/// its decoded ones: in one solid block, or one block per file.
fn build_7z_stored(files: &[(&str, &[u8])], solid: bool) -> Vec<u8> {
    let mut writer = ArchiveWriter::new(std::io::Cursor::new(Vec::new())).expect("7z writer");
    writer.set_content_methods(vec![EncoderMethod::COPY.into()]);
    if solid {
        let entries = files.iter().map(|(name, _)| ArchiveEntry::new_file(name)).collect();
        let readers: Vec<sevenz_rust2::SourceReader<&[u8]>> = files.iter().map(|(_, data)| (*data).into()).collect();
        writer.push_archive_entries(entries, readers).expect("push solid");
    } else {
        for (name, data) in files {
            writer
                .push_archive_entry(ArchiveEntry::new_file(name), Some(*data))
                .expect("push entry");
        }
    }
    writer.finish().expect("finish 7z").into_inner()
}

/// A solid 7z whose wanted member sits behind 16 MiB of prefix, behind a gate a
/// MiB in, plus its parsed index.
fn gated_prefix_archive() -> (ArchiveIndex, Arc<dyn ArchiveByteSource>, Gate) {
    let prefix = incompressible(16 * MIB, 7);
    let bytes = build_7z_stored(
        &[("skip/prefix.bin", &prefix), ("want/last.txt", b"the last one")],
        true,
    );
    let index =
        ArchiveIndex::parse(Arc::new(BytesSource::new(bytes.clone())), ArchiveFormat::SevenZ, None).expect("parse 7z");
    let (source, gate) = GatedSource::with_gate(bytes, MIB as u64);
    (index, source, gate)
}

/// What a producer may still read once its consumer is gone: a read or two in
/// flight, never the rest of the prefix.
const AFTER_DROP_BUDGET: u64 = 2 * MIB as u64;

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn dropping_a_7z_read_mid_prefix_stops_the_decode() {
    let (index, source, gate) = gated_prefix_archive();
    let reader = index
        .open_read("want/last.txt", source, None, &Runtime::current())
        .expect("open");
    gate.assert_stops_after(|| drop(reader), AFTER_DROP_BUDGET);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn dropping_a_7z_folder_copy_mid_prefix_stops_the_decode() {
    let (index, source, gate) = gated_prefix_archive();
    let extract = index.open_subtree_extract("want", source, None, &Runtime::current());
    let consumer = consume(extract);
    gate.assert_stops_after(|| abort_and_wait(consumer), AFTER_DROP_BUDGET);
}

/// A one-pass extract whose consumer stops reading mid-prefix parks its
/// producer on the full channel of pulses; dropping it then (F3 closed, the
/// copy gone) wakes the producer and stops the decode, ❌ never a blocking
/// thread left parked or decoding on. The gate sits 8 MiB into the 16 MiB
/// stored prefix: only a producer that kept decoding reaches it, and held
/// there it never lets go of the source.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn dropping_a_parked_one_pass_extract_mid_prefix_stops_its_producer() {
    use super::ExtractStep;

    let prefix = incompressible(16 * MIB, 13);
    let bytes = build_7z_stored(
        &[("skip/prefix.bin", &prefix), ("want/last.txt", b"the last one")],
        true,
    );
    let index =
        ArchiveIndex::parse(Arc::new(BytesSource::new(bytes.clone())), ArchiveFormat::SevenZ, None).expect("parse 7z");
    let (source, gate) = GatedSource::with_gate(bytes, 8 * MIB as u64);
    let mut extract = index.open_subtree_extract("want", source, None, &Runtime::current());
    for _ in 0..3 {
        assert_eq!(extract.advance().await.expect("a step"), ExtractStep::Draining);
    }
    // No one reads on: the producer fills the channel and parks, far short of
    // the gate.
    drop(extract);
    let released = tokio::task::block_in_place(|| gate.wait_released());
    gate.open();
    assert!(released, "the producer stopped and let go of the source");
}

/// A consumer advancing `extract` until it's aborted, which drops it. A
/// discarded prefix pulses per chunk, and a producer whose pulses nobody takes
/// parks (as it does under a paused copy), so the drain needs one to move.
fn consume(mut extract: super::SubtreeExtractReader) -> tokio::task::JoinHandle<()> {
    tokio::spawn(async move { while let Ok(Some(_)) = extract.next_member().await {} })
}

/// Aborts the `consume` task and returns once it's gone, its extract dropped with it.
/// `abort` alone only schedules the cancel: the gate would then open while the
/// extract still lives, and the producer, finding its pulses still taken, decodes on
/// until a worker gets round to dropping it, past the budget on a busy runner. Runs
/// inside `Gate::drop_at_gate`'s `block_in_place`, where blocking on the runtime is
/// allowed.
fn abort_and_wait(consumer: tokio::task::JoinHandle<()>) {
    consumer.abort();
    let outcome = tokio::runtime::Handle::current().block_on(consumer);
    assert!(
        outcome.as_ref().is_err_and(tokio::task::JoinError::is_cancelled),
        "the consumer was still reading when aborted: {outcome:?}"
    );
}

/// A gzip tar (stored deflate blocks, so packed tracks unpacked) whose wanted
/// member sits behind 16 MiB of prefix, behind a gate a MiB in.
fn gated_prefix_tar() -> (ArchiveIndex, Arc<dyn ArchiveByteSource>, Gate) {
    use std::io::Write;
    let prefix = incompressible(16 * MIB, 11);
    let mut builder = ::tar::Builder::new(Vec::new());
    for (name, data) in [
        ("skip/prefix.bin", prefix.as_slice()),
        ("want/last.txt", b"the last one"),
    ] {
        let mut header = ::tar::Header::new_ustar();
        header.set_size(data.len() as u64);
        header.set_mode(0o644);
        header.set_cksum();
        builder.append_data(&mut header, name, data).expect("append");
    }
    let plain = builder.into_inner().expect("finish tar");
    let mut gz = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::none());
    gz.write_all(&plain).expect("gzip");
    let bytes = gz.finish().expect("gzip finish");
    let format = ArchiveFormat::Tar(super::TarCodec::Gzip);
    let index = ArchiveIndex::parse(Arc::new(BytesSource::new(bytes.clone())), format, None).expect("parse tar");
    let (source, gate) = GatedSource::with_gate(bytes, MIB as u64);
    (index, source, gate)
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn dropping_a_compressed_tar_read_mid_prefix_stops_the_decode() {
    let (index, source, gate) = gated_prefix_tar();
    let reader = index
        .open_read("want/last.txt", source, None, &Runtime::current())
        .expect("open");
    gate.assert_stops_after(|| drop(reader), AFTER_DROP_BUDGET);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn dropping_a_compressed_tar_folder_copy_mid_prefix_stops_the_decode() {
    let (index, source, gate) = gated_prefix_tar();
    let extract = index.open_subtree_extract("want", source, None, &Runtime::current());
    let consumer = consume(extract);
    gate.assert_stops_after(|| abort_and_wait(consumer), AFTER_DROP_BUDGET);
}

async fn read_all(
    index: &ArchiveIndex,
    source: Arc<dyn ArchiveByteSource>,
    path: &str,
) -> Result<Vec<u8>, ArchiveError> {
    let mut reader = index.open_read(path, source, None, &Runtime::current())?;
    let mut out = Vec::new();
    while let Some(chunk) = reader.next_chunk().await {
        out.extend_from_slice(&chunk?);
    }
    Ok(out)
}

/// Every member a folder copy of `root` delivers, in order.
async fn copy_out(index: &ArchiveIndex, source: Arc<dyn ArchiveByteSource>, root: &str) -> Vec<(String, Vec<u8>)> {
    let mut extract = index.open_subtree_extract(root, source, None, &Runtime::current());
    let mut out = Vec::new();
    while let Some(member) = extract.next_member().await.expect("member") {
        let mut bytes = Vec::new();
        while let Some(chunk) = extract.next_chunk().await.expect("chunk") {
            bytes.extend_from_slice(&chunk);
        }
        out.push((member.inner_path, bytes));
    }
    out
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_name_stored_twice_serves_the_later_entry_through_both_routes() {
    for solid in [true, false] {
        let bytes = build_7z_stored(
            &[
                ("dups/one.txt", b"the earlier entry"),
                ("dups/other.txt", b"between them"),
                ("dups/one.txt", b"the later entry, which the tree keeps"),
            ],
            solid,
        );
        let source: Arc<dyn ArchiveByteSource> = Arc::new(BytesSource::new(bytes));
        let index = ArchiveIndex::parse(Arc::clone(&source), ArchiveFormat::SevenZ, None).expect("parse 7z");
        let later: &[u8] = b"the later entry, which the tree keeps";
        assert_eq!(index.get("dups/one.txt").and_then(|n| n.size), Some(later.len() as u64));

        let single = read_all(&index, Arc::clone(&source), "dups/one.txt")
            .await
            .expect("read");
        assert_eq!(single, later, "solid: {solid}: a single read");

        let members = copy_out(&index, source, "dups").await;
        let ones: Vec<&[u8]> = members
            .iter()
            .filter(|(path, _)| path == "dups/one.txt")
            .map(|(_, bytes)| bytes.as_slice())
            .collect();
        assert_eq!(
            ones,
            [later],
            "solid: {solid}: a folder copy serves it once, the later one"
        );
        assert!(members.iter().any(|(path, _)| path == "dups/other.txt"));
    }
}

/// A gzip tar holding `files` in order.
fn build_gzip_tar(files: &[(&str, &[u8])]) -> Vec<u8> {
    use std::io::Write;
    let mut builder = ::tar::Builder::new(Vec::new());
    for (name, data) in files {
        let mut header = ::tar::Header::new_ustar();
        header.set_size(data.len() as u64);
        header.set_mode(0o644);
        header.set_cksum();
        builder.append_data(&mut header, name, *data).expect("append");
    }
    let plain = builder.into_inner().expect("finish tar");
    let mut gz = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::fast());
    gz.write_all(&plain).expect("gzip");
    gz.finish().expect("gzip finish")
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_compressed_tar_name_stored_twice_serves_the_later_member_through_both_routes() {
    let later: &[u8] = b"the later member, which the tree keeps";
    let bytes = build_gzip_tar(&[
        ("dups/one.txt", b"the earlier member"),
        ("dups/other.txt", b"between them"),
        ("dups/one.txt", later),
    ]);
    let source: Arc<dyn ArchiveByteSource> = Arc::new(BytesSource::new(bytes));
    let format = ArchiveFormat::Tar(super::TarCodec::Gzip);
    let index = ArchiveIndex::parse(Arc::clone(&source), format, None).expect("parse tar");
    assert_eq!(index.get("dups/one.txt").and_then(|n| n.size), Some(later.len() as u64));

    let single = read_all(&index, Arc::clone(&source), "dups/one.txt")
        .await
        .expect("read");
    assert_eq!(single, later, "a single read");

    let members = copy_out(&index, source, "dups").await;
    let ones: Vec<&[u8]> = members
        .iter()
        .filter(|(path, _)| path == "dups/one.txt")
        .map(|(_, bytes)| bytes.as_slice())
        .collect();
    assert_eq!(ones, [later], "a folder copy serves it once, the later one");
    assert!(members.iter().any(|(path, _)| path == "dups/other.txt"));
}
