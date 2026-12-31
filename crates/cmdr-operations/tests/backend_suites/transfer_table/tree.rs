//! The tree every cell carries, and what a folder holding it reads as.

use std::io::Read as _;
use std::path::Path;

use cmdr_fs::app_path::AppPath;
use cmdr_fs::volume::Volume;

use super::super::network_transfer_test_support::{place_on, self_describing_bytes, sha256};

/// The folder a cell takes its items from, and the one it puts them in.
pub(super) const FROM: &str = "from";
pub(super) const TO: &str = "to";

/// What a cell picks in the source folder: a file whose name has an accent and spaces, and a folder.
/// The file comes first, so a cell stopped in the folder's big file has something that arrived.
pub(super) const PICKED: [&str; 2] = ["Café visit 1.txt", "album"];

/// Every folder, parents first. `nothing here` stays empty.
const FOLDERS: [&str; 4] = ["album", "album/deep", "album/deep/deeper", "album/nothing here"];

/// The big file's size: a few MB, and no round number, so its last part is a short one on every drive.
const BIG: usize = 3 * 1024 * 1024 + 7;

/// The same for a file this computer's own disk copies to itself, which Linux does 4 MB at a time: big
/// enough that it stops on the way.
const BIG_WITHIN_THE_DISK: usize = 9 * 1024 * 1024 + 7;

/// The big file, which a stopped or paused cell is held in.
pub(super) const BIG_NAME: &str = "clip.bin";

/// The tree a cell carries.
#[derive(Clone, Copy)]
pub(super) struct Tree {
    /// How big its big file is.
    pub(super) big: usize,
}

impl Tree {
    pub(super) const USUAL: Self = Self { big: BIG };
    pub(super) const WITHIN_THE_DISK: Self = Self {
        big: BIG_WITHIN_THE_DISK,
    };
}

/// Every file with its bytes.
fn files(tree: Tree) -> Vec<(&'static str, Vec<u8>)> {
    vec![
        (PICKED[0], b"two coffees, one cake".to_vec()),
        ("album/clip.bin", self_describing_bytes(tree.big, BIG_NAME)),
        ("album/empty.txt", Vec::new()),
        ("album/deep/deeper/note.txt", b"three folders down".to_vec()),
    ]
}

/// Writes the tree into `folder`, which it makes.
pub(super) async fn plant(tree: Tree, volume: &dyn Volume, folder: &Path) {
    let made = std::iter::once(folder.to_path_buf()).chain(FOLDERS.iter().map(|name| folder.join(name)));
    for path in made {
        volume
            .create_directory_all(&place_on(volume, &path))
            .await
            .unwrap_or_else(|e| panic!("making {}: {e:?}", path.display()));
    }
    for (name, bytes) in files(tree) {
        let path = folder.join(name);
        volume
            .create_file(&place_on(volume, &path), &bytes)
            .await
            .unwrap_or_else(|e| panic!("writing {}: {e:?}", path.display()));
    }
}

/// Whether `path` is the big file where a cell picks it up.
pub(super) fn is_the_big_file(path: &AppPath) -> bool {
    path.wire().ends_with(&format!("{FROM}/album/{BIG_NAME}"))
}

/// Whether `path` is one of the picked items where a cell picks it up.
pub(super) fn is_picked(path: &AppPath) -> bool {
    let path = path.wire();
    PICKED.iter().any(|name| path.ends_with(&format!("{FROM}/{name}")))
}

fn folder_line(path: &str) -> String {
    format!("{path}/\tdir")
}

fn file_line(path: &str, bytes: &[u8]) -> String {
    format!("{path}\t{}", sha256(bytes))
}

/// The folder `name` and the tree in it, as `tree_fingerprint` reads them. With an empty `name`,
/// the tree alone.
pub(super) fn whole(tree: Tree, name: &str) -> Vec<String> {
    let under = if name.is_empty() {
        String::new()
    } else {
        format!("{name}/")
    };
    let mut lines = empty(name);
    lines.extend(FOLDERS.iter().map(|folder| folder_line(&format!("{under}{folder}"))));
    lines.extend(
        files(tree)
            .iter()
            .map(|(file, bytes)| file_line(&format!("{under}{file}"), bytes)),
    );
    lines.sort();
    lines
}

/// The folder `name` with nothing in it, as `tree_fingerprint` reads it.
pub(super) fn empty(name: &str) -> Vec<String> {
    if name.is_empty() {
        Vec::new()
    } else {
        vec![folder_line(name)]
    }
}

/// Every line of `lines` is one of [`whole`]'s for the folder `name`: nothing half-written, and
/// nothing of ours.
#[track_caller]
pub(super) fn assert_only_whole_items(tree: Tree, name: &str, lines: &[String]) {
    let expected = whole(tree, name);
    let strange: Vec<_> = lines.iter().filter(|line| !expected.contains(line)).collect();
    assert!(
        strange.is_empty(),
        "nothing but whole items in the {name} folder, got {strange:?}"
    );
}

/// Every item of the tree is whole in the [`FROM`] folder of `left` or in the [`TO`] folder of
/// `arrived`.
#[track_caller]
pub(super) fn assert_nothing_lost(tree: Tree, left: &[String], arrived: &[String]) {
    let lost: Vec<_> = whole(tree, "")
        .into_iter()
        .filter(|line| !left.contains(&format!("{FROM}/{line}")) && !arrived.contains(&format!("{TO}/{line}")))
        .collect();
    assert!(lost.is_empty(), "on neither side after it: {lost:?}");
}

/// [`whole`]'s lines, without a folder around them, for the picked item `name` and all in it.
pub(super) fn lines_of(tree: Tree, name: &str) -> Vec<String> {
    let (itself, inside) = (format!("{name}\t"), format!("{name}/"));
    let mut lines = whole(tree, "");
    lines.retain(|line| line.starts_with(&itself) || line.starts_with(&inside));
    lines
}

/// How many files `lines` holds.
pub(super) fn files_in(lines: &[String]) -> usize {
    lines.iter().filter(|line| !line.ends_with("\tdir")).count()
}

/// What a zip holds, in the same lines. A folder counts whether it has an entry of its own or only
/// shows in a file's path.
pub(super) fn in_zip(bytes: Vec<u8>) -> Vec<String> {
    let mut archive = zip::ZipArchive::new(std::io::Cursor::new(bytes)).expect("the archive opens as a zip");
    let mut lines = Vec::new();
    for index in 0..archive.len() {
        let mut entry = archive.by_index(index).expect("an entry");
        let name = entry.name().expect("a readable entry name").into_owned();
        let path = name.trim_end_matches('/');
        let mut inside = path;
        while let Some((folder, _)) = inside.rsplit_once('/') {
            lines.push(folder_line(folder));
            inside = folder;
        }
        if entry.is_dir() {
            lines.push(folder_line(path));
        } else {
            let mut held = Vec::new();
            entry.read_to_end(&mut held).expect("the entry's bytes");
            lines.push(file_line(path, &held));
        }
    }
    lines.sort();
    // Only folders can repeat here: a zip holding one file twice shows it as a line too many.
    lines.dedup_by(|a, b| a == b && a.ends_with("\tdir"));
    lines
}

/// The tree on this computer's disk, each name where `folder_of` says, read path by path: listing inside the Trash
/// takes a permission on macOS that a test run may not have.
pub(super) fn assert_on_disk(tree: Tree, folder_of: impl Fn(&str) -> std::path::PathBuf) {
    for name in FOLDERS {
        assert!(folder_of(name).is_dir(), "{name} is a folder there");
    }
    for (name, bytes) in files(tree) {
        let held = std::fs::read(folder_of(name)).unwrap_or_else(|e| panic!("reading {name} there: {e}"));
        assert_eq!(sha256(&held), sha256(&bytes), "{name}'s bytes");
    }
}
