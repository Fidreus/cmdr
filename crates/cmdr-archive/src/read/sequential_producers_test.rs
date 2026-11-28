//! The sequential producers (7z and compressed tar) against what the tree
//! promises: a dropped reader stops the decode even while it's discarding a
//! prefix (which sends nothing).

use std::sync::Arc;

use cmdr_fs::rt::Runtime;
use sevenz_rust2::{ArchiveEntry, ArchiveWriter, EncoderMethod};

use super::gated_source::{Gate, GatedSource, incompressible};
use super::{ArchiveByteSource, ArchiveFormat, ArchiveIndex, BytesSource};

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
    gate.assert_stops_after(|| drop(extract), AFTER_DROP_BUDGET);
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
    gate.assert_stops_after(|| drop(extract), AFTER_DROP_BUDGET);
}
