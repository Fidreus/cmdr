//! The unpacked disk as the library's file systems read it, where the endless is stopped.
//!
//! The library keeps every chunk it unpacked and every APFS block it parsed, so a tree that
//! goes round in a few blocks reads the image FILE only once ([`ImageBytes`] never hears of the
//! rest), and one call can go round for as long as the image claims to have nodes:
//!
//! - HFS+ reads the disk at every step, so [`Disk`] asks there whether anybody still waits.
//! - APFS steps through nodes it has parsed without reading anything. Its one limit is the
//!   count a tree's root claims, so [`ApfsDisk`] refuses a claim past [`MAX_NODES`] when the
//!   root goes by.

use std::sync::Arc;

use atlas_fs_core::error::Result;
use atlas_fs_core::io::block::BlockSource;

use super::super::error::ArchiveError;
use super::super::raw::MAX_TREE_NODES;
use super::bytes::ImageBytes;

/// The most nodes one APFS tree may claim. A node holds several items, so a volume with more
/// has more items than are ever listed. Going through them all takes about 0.2 s (M1 Max, release).
const MAX_NODES: u64 = MAX_TREE_NODES as u64;

/// The disk in an image, which gives nothing once nobody waits for it.
pub(super) struct Disk {
    bytes: Arc<ImageBytes>,
    unpacked: Arc<dyn BlockSource>,
}

impl Disk {
    pub(super) fn of(bytes: &Arc<ImageBytes>, unpacked: Arc<dyn BlockSource>) -> Arc<dyn BlockSource> {
        Arc::new(Self {
            bytes: Arc::clone(bytes),
            unpacked,
        })
    }
}

impl BlockSource for Disk {
    fn len(&self) -> u64 {
        self.unpacked.len()
    }

    fn sector_size(&self) -> u32 {
        self.unpacked.sector_size()
    }

    fn read_at(&self, offset: u64, buf: &mut [u8]) -> Result<()> {
        self.bytes.still_wanted()?;
        self.unpacked.read_at(offset, buf)
    }

    fn read_bulk(&self, offset: u64, buf: &mut [u8]) -> Result<()> {
        self.bytes.still_wanted()?;
        self.unpacked.read_bulk(offset, buf)
    }
}

/// The partition an APFS container is in.
pub(super) struct ApfsDisk {
    bytes: Arc<ImageBytes>,
    partition: Arc<dyn BlockSource>,
    block: usize,
}

impl ApfsDisk {
    /// `head` is how the container starts: its superblock.
    pub(super) fn of(bytes: &Arc<ImageBytes>, partition: Arc<dyn BlockSource>, head: &[u8]) -> Arc<dyn BlockSource> {
        Arc::new(Self {
            bytes: Arc::clone(bytes),
            partition,
            block: long(head, 36).and_then(|size| usize::try_from(size).ok()).unwrap_or(0),
        })
    }
}

impl BlockSource for ApfsDisk {
    fn len(&self) -> u64 {
        self.partition.len()
    }

    fn sector_size(&self) -> u32 {
        self.partition.sector_size()
    }

    /// The library reads a node as one whole block. A file's content comes this way too, and a
    /// file may hold such a block of its own: its claim is an honest one, so it passes.
    fn read_at(&self, offset: u64, buf: &mut [u8]) -> Result<()> {
        self.partition.read_at(offset, buf)?;
        if buf.len() == self.block && claimed_nodes(buf).is_some_and(|nodes| nodes > MAX_NODES) {
            let refusal = ArchiveError::TooLarge("an APFS tree that claims too many nodes".to_string());
            return Err(self.bytes.refuse(refusal));
        }
        Ok(())
    }

    fn read_bulk(&self, offset: u64, buf: &mut [u8]) -> Result<()> {
        self.partition.read_bulk(offset, buf)
    }
}

/// How many nodes `block` says its tree has, when it's the root of one. Only a root has that
/// record, at its end, and the record names the block's own size.
fn claimed_nodes(block: &[u8]) -> Option<u64> {
    const IS_ROOT: u8 = 1;
    let info = block.len().checked_sub(40)?;
    let is_root = block.get(32)? & IS_ROOT != 0 && usize::try_from(long(block, info + 4)?) == Ok(block.len());
    let nodes = block.get(info + 32..)?.try_into().ok()?;
    is_root.then_some(u64::from_le_bytes(nodes))
}

fn long(bytes: &[u8], at: usize) -> Option<u32> {
    let field = bytes.get(at..at + 4)?.try_into().ok()?;
    Some(u32::from_le_bytes(field))
}
