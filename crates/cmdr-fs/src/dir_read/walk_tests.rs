use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use super::*;
use crate::testing::TestDir;

/// root/
///   a.txt
///   one/
///     b.txt
///     two/
///       c.txt
///   z/
fn tree() -> TestDir {
    let dir = TestDir::new("dir_walk");
    let root = &dir;
    fs::write(root.join("a.txt"), b"a").expect("write");
    fs::create_dir_all(root.join("one").join("two")).expect("mkdir");
    fs::write(root.join("one").join("b.txt"), b"b").expect("write");
    fs::write(root.join("one").join("two").join("c.txt"), b"c").expect("write");
    fs::create_dir(root.join("z")).expect("mkdir");
    dir
}

fn rel(root: &Path, entry: &WalkEntry) -> String {
    entry
        .path()
        .strip_prefix(root)
        .expect("under root")
        .to_string_lossy()
        .replace('\\', "/")
}

fn collect<I: Iterator<Item = Result<WalkEntry, WalkError>>>(root: &Path, it: I) -> Vec<(String, usize)> {
    let mut out: Vec<(String, usize)> = it
        .map(|e| e.expect("readable"))
        .map(|e| (rel(root, &e), e.depth()))
        .collect();
    out.sort();
    out
}

#[test]
fn yields_the_root_then_everything_with_depths() {
    let dir = tree();
    let got = collect(&dir, walk(&dir));
    let want = vec![
        (String::new(), 0),
        ("a.txt".into(), 1),
        ("one".into(), 1),
        ("one/b.txt".into(), 2),
        ("one/two".into(), 2),
        ("one/two/c.txt".into(), 3),
        ("z".into(), 1),
    ];
    assert_eq!(got, want);
}

#[test]
fn walks_depth_first_with_each_folder_before_its_contents() {
    let dir = tree();
    let order: Vec<PathBuf> = walk(&dir).map(|e| e.expect("readable").into_path()).collect();
    let pos = |p: PathBuf| order.iter().position(|x| *x == p).expect("walked");
    let one = pos(dir.join("one"));
    let two = pos(dir.join("one").join("two"));
    let c = pos(dir.join("one").join("two").join("c.txt"));
    let b = pos(dir.join("one").join("b.txt"));
    assert!(one < two && two < c && one < b);
    // `one`'s subtree is contiguous: nothing outside it lands between `one` and its last entry.
    let last_in_one = b.max(c);
    for p in &order[one..=last_in_one] {
        assert!(p.starts_with(dir.join("one")), "{p:?} interrupts one's subtree");
    }
}

#[test]
fn depth_limits_bound_what_is_yielded() {
    let dir = tree();
    let got = collect(&dir, walk(&dir).min_depth(1).max_depth(1));
    assert_eq!(got, vec![("a.txt".into(), 1), ("one".into(), 1), ("z".into(), 1)]);
}

#[test]
fn a_refused_folder_is_neither_yielded_nor_walked() {
    let dir = tree();
    let got = collect(&dir, walk(&dir).filter_entry(|e| e.file_name() != "one"));
    assert_eq!(got, vec![(String::new(), 0), ("a.txt".into(), 1), ("z".into(), 1)]);
}

#[test]
fn a_refused_file_keeps_its_siblings() {
    let dir = tree();
    let got = collect(&dir, walk(&dir).filter_entry(|e| e.file_name() != "b.txt"));
    assert!(got.contains(&("one/two/c.txt".into(), 3)));
    assert!(!got.iter().any(|(p, _)| p == "one/b.txt"));
}

#[test]
fn skip_current_dir_after_a_folder_skips_its_contents() {
    let dir = tree();
    let mut it = walk(&dir);
    let mut seen = Vec::new();
    while let Some(entry) = it.next() {
        let entry = entry.expect("readable");
        if entry.file_name() == "one" {
            it.skip_current_dir();
        }
        seen.push(rel(&dir, &entry));
    }
    assert!(seen.contains(&"one".to_owned()));
    assert!(!seen.iter().any(|p| p.starts_with("one/")));
    assert!(seen.contains(&"z".to_owned()));
}

#[test]
fn a_missing_root_is_an_error_at_depth_zero() {
    let dir = TestDir::new("dir_walk_missing");
    let mut it = walk(dir.join("nope"));
    let err = it.next().expect("one item").expect_err("nothing there");
    assert_eq!(err.depth(), 0);
    assert_eq!(err.io_error().kind(), io::ErrorKind::NotFound);
    assert!(it.next().is_none());
}

#[cfg(unix)]
#[test]
fn a_linked_root_is_followed_and_a_link_below_it_is_not() {
    let dir = tree();
    let link_root = TestDir::new("dir_walk_link");
    let root = link_root.join("root");
    std::os::unix::fs::symlink(&dir, &root).expect("symlink root");
    std::os::unix::fs::symlink(dir.join("one"), dir.join("z").join("back")).expect("symlink");
    let entries: Vec<WalkEntry> = walk(&root).map(|e| e.expect("readable")).collect();
    let top = &entries[0];
    assert!(top.file_type().is_dir() && top.path_is_symlink());
    let back = entries.iter().find(|e| e.file_name() == "back").expect("listed");
    assert!(back.file_type().is_symlink());
    assert!(
        !entries
            .iter()
            .any(|e| e.path().starts_with(root.join("z").join("back").join(""))
                && e.path() != root.join("z").join("back")),
        "never walks through a link below the root"
    );
}

#[cfg(unix)]
#[test]
fn an_unreadable_folder_is_one_error_and_the_walk_goes_on() {
    use std::os::unix::fs::PermissionsExt;
    // SAFETY: `geteuid` has no preconditions.
    if unsafe { libc::geteuid() } == 0 {
        return; // root reads through mode 000
    }
    let dir = tree();
    let locked = dir.join("one").join("two");
    fs::set_permissions(&locked, fs::Permissions::from_mode(0o000)).expect("lock");
    let items: Vec<_> = walk(&dir).collect();
    fs::set_permissions(&locked, fs::Permissions::from_mode(0o755)).expect("unlock");
    let errors: Vec<_> = items.iter().filter_map(|i| i.as_ref().err()).collect();
    assert_eq!(errors.len(), 1);
    assert_eq!(
        errors[0].depth(),
        2,
        "the folder that wouldn't open carries its own depth"
    );
    assert!(items.iter().flatten().any(|e| e.file_name() == "z"));
}

/// getcmdr/cmdr-reports#140: every folder's close refused, as when the drive left; the walk
/// still finishes, and nothing panics.
#[cfg(unix)]
#[test]
fn a_walk_finishes_through_refused_closes() {
    fn refusing_open(path: &Path) -> io::Result<ReadDir> {
        fn refuse(dir: std::ptr::NonNull<libc::DIR>) -> io::Result<()> {
            platform::CLOSEDIR(dir)?;
            Err(io::Error::from_raw_os_error(libc::ENXIO))
        }
        read_dir_closing_with(path, refuse)
    }
    let dir = tree();
    let got = collect(&dir, walk(&dir).opening_with(refusing_open));
    assert_eq!(got.len(), 7);
}

/// A walk entry's node read follows exactly where its `metadata` does: a linked root
/// reads its target (a selected link to a file sizes as the file), a link below it reads
/// itself. Every size walk reads through `node_stat`, so the hardlink dedup's facts
/// describe the same item its size does.
#[test]
fn a_walk_entrys_node_read_follows_a_linked_root_and_no_link_below_it() {
    if crate::testing::skip_without_symlinks() {
        return;
    }
    let dir = TestDir::new("dir_walk_node_stat");
    fs::write(dir.join("real.txt"), b"the real bytes").expect("write");
    crate::testing::symlink(dir.join("real.txt"), dir.join("alias.txt")).expect("symlink");
    fs::create_dir(dir.join("folder")).expect("mkdir");
    crate::testing::symlink(dir.join("real.txt"), dir.join("folder").join("inner.txt")).expect("symlink");

    let root = walk(dir.join("alias.txt")).next().expect("the root").expect("readable");
    let stat = root.node_stat().expect("the root reads");
    assert_eq!(stat.metadata().len(), 14, "the linked root reads its target's bytes");
    assert_eq!(
        stat.metadata().len(),
        root.metadata().expect("metadata").len(),
        "the node read follows where `metadata` follows"
    );

    let inner = walk(dir.join("folder"))
        .flatten()
        .find(|entry| entry.depth() == 1)
        .expect("the inner link");
    let stat = inner.node_stat().expect("the link reads");
    assert!(stat.metadata().is_symlink(), "a link below the root reads itself");
}
