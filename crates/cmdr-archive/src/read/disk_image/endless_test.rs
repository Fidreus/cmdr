//! Trees that go round inside ONE call into the library, where every block they need is in its
//! cache after the first round. Nothing here reads the file any more, so a cancel that only a
//! read of the file asks about never comes.

use std::io;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use super::super::raw::TreeLimits;
use super::super::source::{ArchiveByteSource, BytesSource};
use super::images::{APFS_LZFSE, Chunk, HFS_LZFSE, Udif, ZERO, disk_of, near};
use super::parse;
use super::store::resealed;
use crate::ArchiveError;

/// How often the one who waits is asked for before they've left.
const PATIENCE: u64 = 20_000;

/// An image whose reader leaves after [`PATIENCE`] questions. Its bytes keep coming, so only
/// the question can stop the work.
struct Abandoned {
    bytes: BytesSource,
    asked: AtomicU64,
}

impl ArchiveByteSource for Abandoned {
    fn size(&self) -> u64 {
        self.bytes.size()
    }

    fn read_at(&self, offset: u64, buf: &mut [u8]) -> io::Result<usize> {
        self.bytes.read_at(offset, buf)
    }

    fn is_wanted(&self) -> bool {
        self.asked.fetch_add(1, Ordering::Relaxed) < PATIENCE
    }
}

const NODE: usize = 4096;

/// Two empty leaves of the catalog that each name the other as the next one, and a header
/// that claims as many nodes as a tree can have.
fn endless_catalog() -> Vec<u8> {
    let mut disk = disk_of(HFS_LZFSE);
    let volume = 20_480;
    let long = |disk: &[u8], at: usize| u32::from_be_bytes(disk[at..at + 4].try_into().expect("four")) as usize;
    let header = volume + 1024;
    assert_eq!(&disk[header..header + 2], b"H+");
    let catalog = volume + long(&disk, header + 272 + 16) * long(&disk, header + 40);
    assert_eq!(long(&disk, catalog + 24), 1, "the first leaf");
    disk[catalog + 36..catalog + 40].copy_from_slice(&u32::MAX.to_be_bytes());
    disk[catalog + NODE..][..4].copy_from_slice(&2_u32.to_be_bytes());
    // The real leaf ends in the middle of the root folder, so listing it goes on to the next.
    disk[catalog + NODE + 10..][..2].copy_from_slice(&3_u16.to_be_bytes());
    for (node, next) in [(2, 3_u32), (3, 2)] {
        let leaf = &mut disk[catalog + node * NODE..][..NODE];
        leaf.fill(0);
        leaf[..4].copy_from_slice(&next.to_be_bytes());
        leaf[8] = 0xff;
        leaf[9] = 1;
        leaf[NODE - 2..].copy_from_slice(&14_u16.to_be_bytes());
    }
    // Compressed, so the chunk the ring is in is read from the file once.
    Udif::zlib(&disk).build()
}

/// An index node of the file system's tree, whose entries lead to `children`.
fn index_node(at: u64, level: u16, children: &[(u64, u64)]) -> Vec<u8> {
    let mut node = vec![0; NODE];
    // Any checksum but none, so it's made right.
    node[0] = 1;
    node[8..16].copy_from_slice(&at.to_le_bytes());
    node[16..24].copy_from_slice(&3_u64.to_le_bytes());
    node[24..28].copy_from_slice(&0x4000_0003_u32.to_le_bytes());
    node[28..32].copy_from_slice(&0xe_u32.to_le_bytes());
    node[34..36].copy_from_slice(&level.to_le_bytes());
    fill_index(&mut node, NODE, children);
    node
}

fn fill_index(node: &mut [u8], values_end: usize, children: &[(u64, u64)]) {
    let table = children.len() * 8;
    node[36..40].copy_from_slice(&(children.len() as u32).to_le_bytes());
    node[40..42].fill(0);
    node[42..44].copy_from_slice(&(table as u16).to_le_bytes());
    for (n, (key, child)) in children.iter().enumerate() {
        let (key_at, value_back) = (n * 8, (n + 1) * 8);
        for (field, value) in [key_at, 8, value_back, 8].into_iter().enumerate() {
            node[56 + n * 8 + field * 2..][..2].copy_from_slice(&(value as u16).to_le_bytes());
        }
        node[56 + table + key_at..][..8].copy_from_slice(&key.to_le_bytes());
        node[values_end - value_back..][..8].copy_from_slice(&child.to_le_bytes());
    }
}

/// How many records `leaf` has up to and with the root folder's first item.
fn root_items_start(leaf: &[u8]) -> u32 {
    const ROOT_FOLDERS_ITEM: u64 = 9 << 60 | 2;
    let short = |at: usize| usize::from(u16::from_le_bytes([leaf[at], leaf[at + 1]]));
    let keys = 56 + short(42);
    let key = |n: usize| &leaf[keys + short(56 + n * 8)..][..8];
    let first = (0..42).position(|n| *key(n) == ROOT_FOLDERS_ITEM.to_le_bytes());
    first.expect("the root holds items") as u32 + 1
}

/// How many levels the file system's tree has over its leaves.
const LEVELS: u16 = 7;

/// A file system tree with its real leaf at the far left. All else is one empty leaf, reached
/// `twigs`^[`LEVELS`] ways: a dozen blocks to read, and more steps than anybody lives.
fn file_system_sharing_leaves(twigs: usize, node_count: u64) -> Vec<u8> {
    const ROOT: usize = 100;
    const FREE: u64 = 2000;
    const SUPERBLOCKS: [usize; 5] = [0, 2, 4, 6, 8];
    // The container alone, with no partitions around it.
    let mut disk = disk_of(APFS_LZFSE)[20_480..][..2572 * NODE].to_vec();
    assert_eq!(&disk[32..36], b"NXSB");
    let sectors = 1_u64 << 50;
    for block in SUPERBLOCKS {
        disk[block * NODE + 40..][..8].copy_from_slice(&(sectors / 8).to_le_bytes());
    }

    let mut root = disk[ROOT * NODE..][..NODE].to_vec();
    assert_eq!(
        u16::from_le_bytes([root[32], root[33]]),
        3,
        "one leaf is the whole tree"
    );
    let real = |level: u16| FREE + u64::from(level);
    let shared = |level: u16| FREE + 100 + u64::from(level);
    let mut put = |at: u64, node: &[u8]| disk[at as usize * NODE..][..NODE].copy_from_slice(node);

    // The real leaf, as no root: its values end 40 bytes later.
    let mut leaf = root.clone();
    leaf.copy_within(1240..NODE - 40, 1280);
    leaf[8..16].copy_from_slice(&real(0).to_le_bytes());
    leaf[24..28].copy_from_slice(&0x4000_0003_u32.to_le_bytes());
    leaf[32] = 2;
    if twigs > 0 {
        // It ends with the root folder's first item, so listing the root goes on to the next.
        let kept = root_items_start(&leaf);
        leaf[36..40].copy_from_slice(&kept.to_le_bytes());
    }
    put(real(0), &leaf);
    let mut empty = index_node(shared(0), 0, &[]);
    empty[32] = 2;
    put(shared(0), &empty);
    for level in 1..LEVELS {
        put(real(level), &index_node(real(level), level, &[(0, real(level - 1))]));
        let twigs = vec![(u64::MAX, shared(level - 1)); twigs];
        put(shared(level), &index_node(shared(level), level, &twigs));
    }
    root[32] = 1;
    root[34..36].copy_from_slice(&LEVELS.to_le_bytes());
    let info = NODE - 40;
    // Its nodes name each other by address, and not through the object map.
    root[info] |= 0x10;
    root[info + 32..].copy_from_slice(&node_count.to_le_bytes());
    let mut children = vec![(0, real(LEVELS - 1))];
    children.extend(vec![(u64::MAX, shared(LEVELS - 1)); twigs]);
    root[56..info].fill(0);
    fill_index(&mut root, info, &children);
    put(ROOT as u64, &root);

    let disk = resealed(&disk);
    let mut image = Udif::stored(&disk);
    let table = &mut image.tables[0];
    table.chunks.pop();
    table.chunks.push(Chunk {
        kind: ZERO,
        sector: table.sectors,
        sectors: sectors - table.sectors,
        offset: 0,
        len: 0,
    });
    table.sectors = sectors;
    image.sectors = sectors;
    image.build()
}

#[test]
fn leaves_that_go_round_stop_when_nobody_waits() {
    let source = Arc::new(Abandoned {
        bytes: BytesSource::new(endless_catalog()),
        asked: AtomicU64::new(0),
    });
    let answer = parse(source.clone(), TreeLimits::READER).err();
    assert!(matches!(answer, Some(ArchiveError::Io { .. })), "{answer:?}");
    assert!(
        source.asked.load(Ordering::Relaxed) >= PATIENCE,
        "it went round until then"
    );
}

#[test]
fn a_tree_whose_branches_share_their_leaves_is_refused() {
    // Without the shared branches it's a sound tree, claim and all.
    let sound = parse(near(&file_system_sharing_leaves(0, 20)), TreeLimits::READER).expect("opens");
    let real = parse(near(APFS_LZFSE), TreeLimits::READER).expect("opens");
    assert_eq!(sound.entries.len(), real.entries.len());

    let endless = parse(near(&file_system_sharing_leaves(150, u64::MAX)), TreeLimits::READER).err();
    assert!(matches!(endless, Some(ArchiveError::TooLarge(_))), "{endless:?}");
}
