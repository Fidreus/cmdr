//! The starting world: each side's store, stacked as its personality says,
//! and seeded with a tree drawn from a fixed name pool. Every file's bytes are
//! unique (a side-and-id prefix) and every date is a fixed instant, so the same
//! [`World`] builds the same trees on every run. The pool and why: `DETAILS.md`
//! § "The world".

use std::io::Write;
use std::sync::Arc;

use cmdr_fs::app_path::{AppPath, PathFlavor};
use cmdr_fs::volume::host::VolumeHost;

use super::personality::{Pair, Personality, SideStack};
use super::program::{Layout, World, ZipOn};
use super::scripted_volume::{CallTrace, Side};

/// Side A's volume id. ❌ Never `"root"`: the delete start runs `std::fs` on
/// the real disk for that id (`write_start.rs`).
pub(crate) const SIDE_A_ID: &str = "test_side_a";
/// Side B's volume id.
pub(crate) const SIDE_B_ID: &str = "test_side_b";

/// `cmdr-fs`' `IN_MEMORY_STREAM_CHUNK_SIZE`, the size a read stream chunks at
/// (private there; a size class crosses it on purpose).
const CHUNK: usize = 64 * 1024;

/// The first instant a seeded date can be (2020-09-13), so no date is ever
/// relative to the wall clock.
pub(crate) const EPOCH: u64 = 1_600_000_000;

/// How far past [`EPOCH`] a seeded date reaches: three years.
const DATE_SPAN: u64 = 3 * 365 * 86_400;

/// The names a tree draws from, chosen to clash across sides: a case variant,
/// an NFC/NFD pair, a `name (1)` that a Rename's suffix collides with, and a
/// name that is a file on one side and a folder on the other.
const POOL: [&str; 12] = [
    "notes.txt",
    "album/one.bin",
    "a",
    "x (1).txt",
    "Notes.txt",
    "caf\u{e9}.txt",
    "cafe\u{301}.txt",
    "album/two.bin",
    "a/notes.txt",
    "album/inner/deep.bin",
    "x.txt",
    "docs/a/x (1).txt",
];

/// The empty folder every side starts with, a destination with nothing in it.
const INBOX: &str = "/inbox";

/// Where the world's archive sits, on the side the world names.
pub(crate) const ZIP: &str = "/box.zip";

/// How many pool names the archive holds at most.
const ZIP_ENTRIES: usize = 5;

/// A small deterministic generator (SplitMix64): the harness's only source of
/// "random", seeded from the input.
pub(crate) struct SplitMix(u64);

impl SplitMix {
    /// A generator seeded with `seed`.
    pub(crate) fn new(seed: u64) -> Self {
        Self(seed)
    }

    /// The next 64 bits.
    pub(crate) fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        z ^ (z >> 31)
    }

    /// The next byte.
    pub(crate) fn byte(&mut self) -> u8 {
        self.next().to_le_bytes()[0]
    }

    /// A value below `bound` (non-zero).
    pub(crate) fn below(&mut self, bound: u64) -> u64 {
        self.next() % bound
    }
}

/// Both sides as the run holds them. A same-volume pair has side A only, and
/// side B reads as side A.
pub(crate) struct Sides {
    a: SideStack,
    b: Option<SideStack>,
    /// The side the world put [`ZIP`] on.
    zip: Option<Side>,
    /// The host the engine and every archive volume run on.
    host: VolumeHost,
}

impl Sides {
    /// The side holding the world's archive, if the world has one.
    pub(crate) fn zip_side(&self) -> Option<Side> {
        self.zip
    }

    /// The host the engine's archive volumes run on.
    pub(crate) fn host(&self) -> &VolumeHost {
        &self.host
    }

    /// The stack playing `side`.
    pub(crate) fn get(&self, side: Side) -> &SideStack {
        match (side, &self.b) {
            (Side::B, Some(b)) => b,
            _ => &self.a,
        }
    }

    /// The volume id the engine knows `side` by.
    pub(crate) fn id(&self, side: Side) -> &'static str {
        match (side, &self.b) {
            (Side::B, Some(_)) => SIDE_B_ID,
            _ => SIDE_A_ID,
        }
    }

    /// The side opposite `side`: itself in a same-volume pair.
    pub(crate) fn other(&self, side: Side) -> Side {
        match (side, &self.b) {
            (_, None) => Side::A,
            (Side::A, Some(_)) => Side::B,
            (Side::B, Some(_)) => Side::A,
        }
    }

    /// Every distinct side, A first.
    pub(crate) fn all(&self) -> Vec<(Side, &SideStack)> {
        let mut all = vec![(Side::A, &self.a)];
        if let Some(b) = &self.b {
            all.push((Side::B, b));
        }
        all
    }
}

/// Builds both sides' stacks over `trace` and seeds their trees, and the
/// archive where the world puts one.
pub(crate) async fn build(world: &World, trace: &Arc<CallTrace>, host: VolumeHost) -> Sides {
    let (a, b) = match world.pair {
        Pair::Two(a, b) => (a, Some(b)),
        Pair::Same(a) => (a, None),
    };
    let stack = |personality: Personality, side: Side, id: &str| personality.stack(personality.store(id), side, trace);
    let zip = match world.zip {
        ZipOn::Neither => None,
        ZipOn::A => Some(Side::A),
        ZipOn::B => Some(Side::B),
    };
    let sides = Sides {
        a: stack(a, Side::A, SIDE_A_ID),
        b: b.map(|b| stack(b, Side::B, SIDE_B_ID)),
        zip,
        host,
    };
    let picks_a = picks(world, Side::A);
    seed_tree(&sides.a, world, Side::A, &picks_a).await;
    if let Some(b) = &sides.b {
        let picks_b = if world.layout == Layout::Mirrored {
            picks_a
        } else {
            picks(world, Side::B)
        };
        seed_tree(b, world, Side::B, &picks_b).await;
    }
    if let Some(side) = sides.zip {
        sides
            .get(side)
            .store
            .import_file_at(app(ZIP), zip_bytes(world), Some(EPOCH))
            .await
            .expect("the archive's name is free");
    }
    assert_bytes_unique(&sides).await;
    sides
}

/// The oracle tracks a file by its bytes, so two files holding the same
/// bytes would let one's loss hide behind the other.
async fn assert_bytes_unique(sides: &Sides) {
    let snapshot = super::judge::snapshot(sides).await;
    let mut seen = std::collections::BTreeSet::new();
    for (volume, path, bytes) in snapshot.files() {
        assert!(
            seen.insert(bytes),
            "world: the bytes at {volume}:{path} are another file's too"
        );
    }
}

/// The deepest pool name a layout draws (in path components).
fn max_depth(layout: Layout) -> usize {
    match layout {
        Layout::Flat => 1,
        Layout::Nested => 2,
        Layout::Deep | Layout::Mirrored => 3,
    }
}

/// Which pool names `side` draws, in pool order.
fn picks(world: &World, side: Side) -> Vec<usize> {
    draw(world, side_rng(world, side), usize::from(world.files))
}

/// `count` pool names the layout allows, drawn on `rng`, in pool order.
fn draw(world: &World, mut rng: SplitMix, count: usize) -> Vec<usize> {
    let mut allowed: Vec<usize> = (0..POOL.len())
        .filter(|&at| POOL[at].split('/').count() <= max_depth(world.layout))
        .collect();
    // A Fisher-Yates shuffle on the side's own generator.
    for at in (1..allowed.len()).rev() {
        let other = usize::try_from(rng.below(u64::try_from(at + 1).expect("a small count"))).expect("an index");
        allowed.swap(at, other);
    }
    allowed.truncate(count);
    allowed.sort_unstable();
    allowed
}

/// The generator for the archive's entries: the world's seed, salted apart
/// from both sides.
fn zip_rng(world: &World) -> SplitMix {
    SplitMix::new(u64::from(world.seed) << 8 | 0xc)
}

/// The world's archive: up to [`ZIP_ENTRIES`] pool names (so they clash with
/// both trees), each file under explicit folder entries, every byte its own
/// (`z<pool index>|`), dated like a seeded file. Written by the `zip` crate
/// with Cmdr's own entry-date convention, so the reader reads the exact second.
fn zip_bytes(world: &World) -> Vec<u8> {
    let count = usize::from(world.files).clamp(2, ZIP_ENTRIES);
    let names = draw(world, zip_rng(world), count);
    let mut rng = zip_rng(world);
    for _ in 0..POOL.len() {
        rng.next();
    }
    let mut cursor = std::io::Cursor::new(Vec::new());
    let mut writer = zip::ZipWriter::new(&mut cursor);
    let mut folders: Vec<String> = Vec::new();
    let mut files: Vec<&str> = Vec::new();
    for &at in &names {
        let name = POOL[at];
        // A name the archive holds as the other kind already stays out, as in a tree.
        let parts: Vec<&str> = name.split('/').collect();
        let mut fits = !folders.iter().any(|folder| folder == name);
        for depth in 1..parts.len() {
            let folder = parts[..depth].join("/");
            fits &= !files.contains(&folder.as_str());
        }
        if !fits {
            continue;
        }
        for depth in 1..parts.len() {
            let folder = parts[..depth].join("/");
            if !folders.contains(&folder) {
                // Dated, or the `zip` crate stamps the wall clock.
                let dated = cmdr_archive::mutator::with_entry_mtime(
                    zip::write::SimpleFileOptions::default(),
                    std::time::UNIX_EPOCH + std::time::Duration::from_secs(EPOCH),
                );
                writer
                    .add_directory(format!("{folder}/"), dated)
                    .expect("a folder entry");
                folders.push(folder);
            }
        }
        let id = u8::try_from(at).expect("a pool index");
        let bytes = file_bytes("z", id, size_class(&mut rng));
        let date = std::time::UNIX_EPOCH + std::time::Duration::from_secs(EPOCH + rng.below(DATE_SPAN));
        let options = cmdr_archive::mutator::with_entry_mtime(zip::write::SimpleFileOptions::default(), date);
        writer.start_file(name, options).expect("a file entry");
        writer.write_all(&bytes).expect("the entry's bytes");
        files.push(name);
    }
    writer.finish().expect("the archive closes");
    cursor.into_inner()
}

/// The generator for `side`'s tree: the world's seed, salted by side.
fn side_rng(world: &World, side: Side) -> SplitMix {
    let salt = match side {
        Side::A => 0xa,
        Side::B => 0xb,
    };
    SplitMix::new(u64::from(world.seed) << 8 | salt)
}

/// Seeds `stack`'s store with the `picks`, each file under its folders. A pick
/// whose path the tree already holds as the other kind (the file `a`, then
/// `a/notes.txt`) is left out, the same way on every run.
async fn seed_tree(stack: &SideStack, world: &World, side: Side, picks: &[usize]) {
    let store = &stack.store;
    let mut rng = side_rng(world, side);
    // Past the shuffle's draws, so sizes and dates don't echo the picks.
    for _ in 0..POOL.len() {
        rng.next();
    }
    store
        .import_folder_at(app(INBOX), Some(EPOCH))
        .await
        .expect("a fresh store takes the inbox");
    for &at in picks {
        if !make_parents(stack, POOL[at]).await {
            continue;
        }
        let id = u8::try_from(at).expect("a pool index");
        let bytes = file_bytes(&tag(side), id, size_class(&mut rng));
        let date = EPOCH + rng.below(DATE_SPAN);
        // A name the tree holds already (a folder `a` before the file `a`) stays out.
        let _ = store
            .import_file_at(app(&format!("/{}", POOL[at])), bytes, Some(date))
            .await;
    }
}

/// `text` as the app path it spells on a side (every side is a POSIX volume).
pub(crate) fn app(text: &str) -> &AppPath {
    AppPath::from_normalized_as(text, PathFlavor::Posix).expect("a canonical POSIX app path")
}

/// Creates the missing parent folders of the pool name `relative`; false when
/// one of them is a file.
async fn make_parents(stack: &SideStack, relative: &str) -> bool {
    let names: Vec<&str> = relative.split('/').collect();
    for depth in 1..names.len() {
        let folder = format!("/{}", names[..depth].join("/"));
        match stack.store.import_folder_at(app(&folder), Some(EPOCH)).await {
            Ok(()) => {}
            Err(_) if is_folder(stack, &folder) => {}
            Err(_) => return false,
        }
    }
    true
}

/// Whether the store holds a folder at `path`.
fn is_folder(stack: &SideStack, path: &str) -> bool {
    stack
        .store
        .held_entries()
        .iter()
        .any(|entry| entry.path == path && entry.is_directory)
}

/// A side's content tag.
fn tag(side: Side) -> String {
    match side {
        Side::A => "a".to_owned(),
        Side::B => "b".to_owned(),
    }
}

/// A file's size: small, one chunk plus one byte, or three chunks.
fn size_class(rng: &mut SplitMix) -> usize {
    match rng.below(4) {
        0 | 1 => 16 + usize::try_from(rng.below(48)).expect("small"),
        2 => CHUNK + 1,
        _ => 3 * CHUNK,
    }
}

/// `len` bytes no other file in the program holds: `tag` and `id` lead, then a
/// filler that depends on both.
pub(crate) fn file_bytes(tag: &str, id: u8, len: usize) -> Vec<u8> {
    let mut bytes = format!("{tag}{id:03}|").into_bytes();
    let mut fill = id.wrapping_mul(31) ^ tag.bytes().fold(0, u8::wrapping_add);
    while bytes.len() < len {
        bytes.push(fill);
        fill = fill.wrapping_add(7);
    }
    bytes
}

/// The bytes and date the `n`th touch of the program writes: unique like a
/// seeded file's, dated after every seeded date.
pub(crate) fn touch(world: &World, n: u8) -> (Vec<u8>, u64) {
    let mut rng = SplitMix::new(u64::from(world.seed) << 8 | 0x7 | u64::from(n) << 32);
    let bytes = file_bytes("t", n, size_class(&mut rng));
    (bytes, EPOCH + DATE_SPAN + rng.below(DATE_SPAN))
}
