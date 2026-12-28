//! Images made to hurt: every one ends in an answer, soon, and none reads outside the file.

use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use atlas_fs_core::fs::NodeKind;
use cmdr_fs::volume::DiskImageFault;

use super::super::name::MAX_COMPONENT_DEPTH;
use super::super::raw::TreeLimits;
use super::images::{
    Chunk, Counted, FakeItem, FakeVolume, HFS_BZIP2, HFS_LZFSE, REAL, Udif, ZERO, ZLIB, disk_of, image_of, item, near,
    paths, walked,
};
use super::{VolumeKind, facts, parse};
use crate::ArchiveError;

fn fault(error: &ArchiveError) -> Option<DiskImageFault> {
    match error {
        ArchiveError::DiskImage { fault, .. } => Some(*fault),
        _ => None,
    }
}

fn refusal(image: &[u8]) -> ArchiveError {
    parse(near(image), TreeLimits::READER).err().expect("refused")
}

fn walk_refusal(volume: FakeVolume) -> ArchiveError {
    let image = image_of(vec![("Fake", VolumeKind::Apfs, volume)]);
    walked(&image, TreeLimits::READER).err().expect("refused")
}

// ── The container ───────────────────────────────────────────────────────────

#[test]
fn kinds_we_dont_open_say_which_they_are() {
    let with_head = |head: &[u8]| {
        let mut image = vec![0; 4096];
        image[..head.len()].copy_from_slice(head);
        image
    };
    assert_eq!(
        fault(&refusal(&with_head(b"encrcdsa"))),
        Some(DiskImageFault::Encrypted)
    );
    let mut old_encrypted = vec![0; 4096];
    old_encrypted[4088..].copy_from_slice(b"cdsaencr");
    assert_eq!(fault(&refusal(&old_encrypted)), Some(DiskImageFault::Encrypted));
    assert_eq!(fault(&refusal(&with_head(b"sprs"))), Some(DiskImageFault::Unsupported));
    assert_eq!(fault(&refusal(&with_head(b"shdw"))), Some(DiskImageFault::Unsupported));

    let sound = Udif::stored(&disk_of(HFS_BZIP2));
    let mut parts = sound.clone();
    parts.segments = 2;
    assert_eq!(fault(&refusal(&parts.build())), Some(DiskImageFault::Unsupported));
    let mut newer = sound.clone();
    newer.version = 5;
    assert_eq!(fault(&refusal(&newer.build())), Some(DiskImageFault::Unsupported));
    let mut packed = sound;
    packed.tables[0].chunks[0].kind = 0x8000_0099;
    assert_eq!(fault(&refusal(&packed.build())), Some(DiskImageFault::Unsupported));
}

#[test]
fn a_file_that_is_no_image_is_refused() {
    for bytes in [&b""[..], b"hello", &[0; 511], &[0; 512], &[0xff; 5000]] {
        assert_eq!(
            fault(&refusal(bytes)),
            Some(DiskImageFault::Damaged),
            "{} bytes",
            bytes.len()
        );
    }
}

#[test]
fn a_property_list_past_the_cap_or_the_file_is_never_read() {
    let mut big = Udif::stored(&disk_of(HFS_BZIP2));
    big.data.resize(10 * 1024 * 1024, 0);
    big.list_claim = Some((0, 9 * 1024 * 1024));
    let source = Counted::new(&big.build(), true);
    let error = parse(source.clone(), TreeLimits::READER).err().expect("refused");
    assert!(matches!(error, ArchiveError::TooLarge(_)), "{error:?}");
    assert!(source.taken() < 64 * 1024, "refused before it's read");

    for claim in [
        (0, 0),
        (u64::MAX, 1),
        (1, u64::MAX),
        (u64::MAX - 1, 100),
        (0, u64::MAX / 2),
    ] {
        big.list_claim = Some(claim);
        assert_eq!(
            fault(&refusal(&big.build())),
            Some(DiskImageFault::Damaged),
            "{claim:?}"
        );
    }
}

/// Every way a table can lie about its chunks. Each was a sound table before.
#[test]
fn a_chunk_table_that_lies_is_refused() {
    type Spoil = fn(&mut Vec<Chunk>);
    let lies: [(&str, Spoil); 6] = [
        ("a hole", |chunks| {
            chunks.remove(1);
        }),
        ("an overlap", |chunks| chunks[1].sector -= 1),
        ("past the end", |chunks| chunks[0].sectors = u64::MAX),
        ("a stored chunk cut short", |chunks| chunks[0].len -= 1),
        ("out of order", |chunks| chunks.swap(0, 1)),
        ("nothing at all", Vec::clear),
    ];
    let sound = Udif::stored(&disk_of(HFS_BZIP2));
    for (what, spoil) in lies {
        let mut lying = sound.clone();
        spoil(&mut lying.tables[0].chunks);
        assert_eq!(fault(&refusal(&lying.build())), Some(DiskImageFault::Damaged), "{what}");
    }

    let mut bomb = sound.clone();
    bomb.tables[0].chunks = vec![Chunk {
        kind: ZLIB,
        sector: 0,
        sectors: 1 << 30,
        offset: 0,
        len: 100,
    }];
    bomb.tables[0].sectors = 1 << 30;
    bomb.sectors = 1 << 30;
    assert!(matches!(refusal(&bomb.build()), ArchiveError::TooLarge(_)));

    // A stored chunk outside the file reads nothing outside it.
    let mut outside = sound;
    outside.tables[0].chunks[0].offset = u64::MAX - 5;
    assert_eq!(fault(&refusal(&outside.build())), Some(DiskImageFault::Damaged));
}

/// A few bytes can claim a disk of exabytes, all zeros: neither opening nor checking it
/// takes more for that.
#[test]
fn exabytes_of_zeros_cost_nothing() {
    let disk = disk_of(HFS_BZIP2);
    let mut vast = Udif::stored(&disk);
    let table = &mut vast.tables[0];
    let more = (1 << 53) - table.sectors;
    table.chunks.pop();
    table.chunks.push(Chunk {
        kind: ZERO,
        sector: table.sectors,
        sectors: more,
        offset: 0,
        len: 0,
    });
    table.sectors += more;
    vast.sectors += more;
    let image = vast.build();
    let source = near(&image);
    let opened = parse(Arc::clone(&source), TreeLimits::READER).expect("opens").image;
    let looked = AtomicU64::new(0);
    let verdict = opened.checksums.check(&opened.bytes, &source, Arc::new(|| true), &|_| {
        looked.fetch_add(1, Ordering::Relaxed);
    });
    assert_eq!(verdict.as_ref().err().and_then(fault), Some(DiskImageFault::Damaged));
    assert!(looked.load(Ordering::Relaxed) < 100);
}

/// Cut anywhere, or with a byte changed anywhere: an answer every time, ❌ never a panic.
#[test]
fn spoiled_real_images_always_get_an_answer() {
    for (what, image) in REAL {
        for cut in (0..image.len()).step_by(image.len() / 40) {
            assert!(
                parse(near(&image[..cut]), TreeLimits::READER).is_err(),
                "{what} cut at {cut}"
            );
        }
        for at in (0..image.len()).step_by(image.len() / 60) {
            let mut spoiled = image.to_vec();
            spoiled[at] ^= 0x5a;
            let _ = parse(near(&spoiled), TreeLimits::READER);
        }
    }
    // And under the container, in the volume's own records, where a checksum the image's
    // maker put there would be right too.
    let disk = disk_of(HFS_LZFSE);
    for at in (0..disk.len()).step_by(disk.len() / 60) {
        let mut spoiled = disk.clone();
        spoiled[at] ^= 0x5a;
        let _ = parse(near(&spoiled), TreeLimits::READER);
    }
}

// ── The volumes ─────────────────────────────────────────────────────────────

fn folder(node: u64, children: &[(&str, u64)]) -> FakeItem {
    let mut folder = item(node, NodeKind::Directory);
    folder.children = children.iter().map(|(name, node)| (name.to_string(), *node)).collect();
    folder
}

#[test]
fn a_folder_that_holds_itself_ends() {
    let itself = FakeVolume::of(vec![("loop", folder(2, &[("again", 2)]))]);
    assert_eq!(fault(&walk_refusal(itself)), Some(DiskImageFault::Unsupported));
    let root = FakeVolume::of(vec![("up", folder(2, &[("root", 1)]))]);
    assert_eq!(fault(&walk_refusal(root)), Some(DiskImageFault::Unsupported));
    let mut endless = FakeVolume::of(vec![("file", item(2, NodeKind::File))]);
    endless.endless = Some(1);
    assert_eq!(fault(&walk_refusal(endless)), Some(DiskImageFault::Damaged));
}

#[test]
fn folders_nested_too_deep_are_refused() {
    let nested = |depth: u64| {
        let mut volume = FakeVolume::of(vec![("d", folder(2, &[]))]);
        for node in 2..=depth {
            volume.items.insert(node, folder(node, &[("d", node + 1)]));
        }
        volume.items.insert(depth + 1, folder(depth + 1, &[]));
        volume
    };
    assert!(matches!(
        walk_refusal(nested(MAX_COMPONENT_DEPTH as u64)),
        ArchiveError::TooLarge(_)
    ));
    let fine = image_of(vec![("Fake", VolumeKind::Apfs, nested(100))]);
    assert_eq!(walked(&fine, TreeLimits::READER).expect("walks").entries.len(), 100);
}

#[test]
fn more_items_or_longer_paths_than_a_tree_may_hold_are_refused() {
    let names: Vec<String> = (0..2000).map(|n| format!("file {n}")).collect();
    let full_of = |kind: NodeKind| {
        let items = names
            .iter()
            .enumerate()
            .map(|(n, name)| (name.as_str(), item(n as u64 + 2, kind)));
        image_of(vec![("Fake", VolumeKind::Apfs, FakeVolume::of(items.collect()))])
    };
    let image = full_of(NodeKind::File);
    let within =
        |nodes, path_bytes| walked(&image, TreeLimits { nodes, path_bytes }).map(|walked| walked.entries.len());
    assert_eq!(within(2001, 1 << 20), Ok(2000));
    assert_eq!(within(2000, 1 << 20), Err(ArchiveError::TooManyItems { max: 2000 }));
    assert_eq!(within(2001, 1000), Err(ArchiveError::PathsTooLong { max: 1000 }));

    // Pipes and devices are left out of the list, and held in memory all the same.
    let limits = TreeLimits {
        nodes: 2000,
        path_bytes: 1 << 20,
    };
    let pipes = walked(&full_of(NodeKind::Other), limits).map(|walked| walked.entries.len());
    assert_eq!(pipes, Err(ArchiveError::TooManyItems { max: 2000 }));
}

/// A name is a path component or the image is damaged: ❌ never a way out of the folder.
#[test]
fn an_impossible_name_is_refused() {
    for name in ["", ".", "..", "a/b", "../../outside", "/etc"] {
        let volume = FakeVolume::of(vec![(name, item(2, NodeKind::File))]);
        assert_eq!(fault(&walk_refusal(volume)), Some(DiskImageFault::Damaged), "{name:?}");
    }
    let twice = FakeVolume::of(vec![
        ("same", item(2, NodeKind::File)),
        ("same", item(3, NodeKind::File)),
    ]);
    assert_eq!(fault(&walk_refusal(twice)), Some(DiskImageFault::Damaged));

    // On HFS+ a `/` is what a Mac shows as `:`, so it stays one component there.
    let hfs = FakeVolume::of(vec![
        ("a/b", item(2, NodeKind::File)),
        ("n\0l", item(3, NodeKind::File)),
    ]);
    let image = image_of(vec![("Fake", VolumeKind::HfsPlus, hfs)]);
    let found = walked(&image, TreeLimits::READER).expect("walks");
    assert_eq!(paths(&found), ["a:b", "n\u{2400}l"]);
}

#[test]
fn a_panic_in_the_library_is_a_damaged_image() {
    let mut volume = FakeVolume::of(vec![("file", item(2, NodeKind::File))]);
    volume.panics_on = Some(2);
    assert_eq!(fault(&walk_refusal(volume)), Some(DiskImageFault::Damaged));
}

#[test]
fn attributes_past_the_cap_are_refused_before_theyre_read() {
    let mut file = item(2, NodeKind::File);
    file.xattrs = vec![("com.example.big".to_string(), u64::MAX, None)];
    let node = file.metadata.node;
    let image = image_of(vec![("Fake", VolumeKind::Apfs, FakeVolume::of(vec![("file", file)]))]);
    let _bound = image.bytes.bind(near(&[]), Arc::new(|| true));
    let volume = &image.volumes[0];
    let error = facts::xattrs(&image.bytes, volume.files.as_ref(), volume.kind, node).expect_err("refused");
    assert!(matches!(error, ArchiveError::TooLarge(_)), "{error:?}");
}

#[test]
fn several_volumes_are_a_folder_each_and_one_is_none() {
    let volume = || {
        FakeVolume::of(vec![
            ("file", item(2, NodeKind::File)),
            ("pipe", item(3, NodeKind::Other)),
        ])
    };
    let two = image_of(vec![
        ("Same", VolumeKind::Apfs, volume()),
        ("Same", VolumeKind::HfsPlus, volume()),
        ("..", VolumeKind::Apfs, volume()),
    ]);
    let found = walked(&two, TreeLimits::READER).expect("walks");
    assert_eq!(
        paths(&found),
        [
            "Same",
            "Same 2",
            "Same 2/file",
            "Same/file",
            "Untitled",
            "Untitled/file"
        ]
    );
    let one = image_of(vec![("Same", VolumeKind::Apfs, volume())]);
    assert_eq!(paths(&walked(&one, TreeLimits::READER).expect("walks")), ["file"]);
}
