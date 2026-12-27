//! A file of the zip edited in the person's own app and coming back
//! (`Changeset::edited`): only its content is new, and everything else in the zip,
//! what the file wears included, is as it was.

use super::*;
use crate::read::{ArchiveFormat, ArchiveIndex, LocalFileSource};
use crate::test_fixtures::{apple_double_sidecar, build_zip, deflated, stored, with_unix_mode};
use std::collections::HashMap;
use std::path::PathBuf;

use cmdr_fs::testing::TestDir;

const NEW: &[u8] = b"the version from the editor, longer than the old one";

struct Fixture {
    dir: TestDir,
    zip: PathBuf,
}

impl Fixture {
    fn new(bytes: &[u8]) -> Self {
        let dir = TestDir::new("mutator-edited-file");
        let zip = dir.join("a.zip");
        std::fs::write(&zip, bytes).expect("write the zip");
        Self { dir, zip }
    }

    fn edited(&self, inner: &str) -> Changeset {
        let local = self.dir.join("snapshot");
        std::fs::write(&local, NEW).expect("write the snapshot");
        #[cfg(target_os = "macos")]
        xattr_of_an_editor(&local);
        Changeset {
            adds: vec![AddEntry {
                inner_path: inner.to_string(),
                source: AddSource::LocalPath(local),
            }],
            replaced_files: vec![inner.to_string()],
            edited: true,
            ..Changeset::default()
        }
    }

    fn names(&self) -> Vec<String> {
        let archive = ZipArchive::new(File::open(&self.zip).expect("open")).expect("parses");
        archive
            .file_names()
            .map(|name| name.expect("a name").into_owned())
            .collect()
    }

    fn index(&self) -> ArchiveIndex {
        let source = LocalFileSource::open(&self.zip).expect("open");
        ArchiveIndex::parse(std::sync::Arc::new(source), ArchiveFormat::Zip, None).expect("parses")
    }

    fn read(&self, inner: &str) -> Vec<u8> {
        let mut archive = ZipArchive::new(File::open(&self.zip).expect("open")).expect("parses");
        let mut bytes = Vec::new();
        let mut entry = archive.by_name(inner).expect("the entry");
        entry.read_to_end(&mut bytes).expect("reads");
        bytes
    }
}

/// A tag on the local copy, which a new file would bring along as a sidecar.
#[cfg(target_os = "macos")]
fn xattr_of_an_editor(path: &Path) {
    let set = std::process::Command::new("xattr")
        .args(["-w", "com.apple.metadata:kMDItemComment", "local only"])
        .arg(path)
        .status()
        .expect("xattr runs");
    assert!(set.success());
}

#[test]
fn a_saved_file_keeps_its_place_its_mode_and_its_sidecar() {
    let sidecar = apple_double_sidecar(&[("com.apple.metadata:_kMDItemUserTags", b"red")]);
    let fixture = Fixture::new(&build_zip(&[
        deflated("first.txt", "first"),
        with_unix_mode("run.sh", "old", 0o755),
        stored("__MACOSX/._run.sh", sidecar.clone()),
        deflated("last.txt", "last"),
    ]));
    let before = fixture.names();
    let (first, last) = (fixture.index().get("first.txt"), fixture.index().get("last.txt"));

    let changeset = Changeset {
        modes: HashMap::from([("run.sh".to_string(), 0o755)]),
        ..fixture.edited("run.sh")
    };
    apply(&fixture.zip, &changeset, &NoHooks).expect("lands");

    assert_eq!(fixture.names(), before, "the same entries in the same order");
    assert_eq!(fixture.read("run.sh"), NEW);
    assert_eq!(fixture.read("__MACOSX/._run.sh"), sidecar);
    assert_eq!(fixture.index().get("run.sh").and_then(|node| node.mode), Some(0o755));
    assert_eq!(
        fixture.index().get("first.txt"),
        first,
        "what's kept wears what it wore"
    );
    assert_eq!(fixture.index().get("last.txt"), last);
}

#[test]
fn a_file_stored_uncompressed_stays_uncompressed() {
    for level in [None, Some(9)] {
        let fixture = Fixture::new(&build_zip(&[stored("raw.bin", "old"), deflated("text.txt", "old")]));
        for inner in ["raw.bin", "text.txt"] {
            let changeset = Changeset {
                compression_level: level,
                ..fixture.edited(inner)
            };
            apply(&fixture.zip, &changeset, &NoHooks).expect("lands");
        }
        let mut archive = ZipArchive::new(File::open(&fixture.zip).expect("open")).expect("parses");
        let method = |archive: &mut ZipArchive<File>, name| archive.by_name(name).expect("there").compression();
        assert_eq!(method(&mut archive, "raw.bin"), CompressionMethod::Stored);
        assert_eq!(method(&mut archive, "text.txt"), CompressionMethod::Deflated);
        assert_eq!(fixture.read("raw.bin"), NEW);
    }
}

/// What the editor or the download left on the local copy is nobody's business in the zip.
#[test]
fn a_new_file_beside_it_brings_no_xattrs_and_gets_its_mode() {
    let fixture = Fixture::new(&build_zip(&[deflated("a.txt", "old")]));
    let changeset = Changeset {
        replaced_files: Vec::new(),
        modes: HashMap::from([("a (my edit).txt".to_string(), 0o600)]),
        ..fixture.edited("a (my edit).txt")
    };
    apply(&fixture.zip, &changeset, &NoHooks).expect("lands");
    assert_eq!(fixture.names(), ["a.txt", "a (my edit).txt"]);
    let mode = fixture.index().get("a (my edit).txt").and_then(|node| node.mode);
    assert_eq!(mode, Some(0o600));
}

/// The checksum the conflict check goes by: the content's, whatever the entry's date and method.
#[test]
fn a_kept_file_keeps_its_checksum_through_another_ones_save() {
    let fixture = Fixture::new(&build_zip(&[deflated("a.txt", "same"), stored("b.txt", "same")]));
    let index = fixture.index();
    let checksum = index.zip_crc32("a.txt");
    assert!(checksum.is_some());
    assert_eq!(checksum, index.zip_crc32("b.txt"), "the method isn't in it");
    apply(&fixture.zip, &fixture.edited("b.txt"), &NoHooks).expect("lands");
    let index = fixture.index();
    assert_eq!(index.zip_crc32("a.txt"), checksum);
    assert_ne!(index.zip_crc32("b.txt"), checksum);
    assert_eq!(index.zip_crc32("no such file"), None);
}

#[test]
fn a_new_archive_the_host_turns_down_never_lands() {
    struct No;
    impl MutationHooks for No {
        fn check_built(&self, new_archive: &Path) -> Result<(), MutationError> {
            assert!(
                ZipArchive::new(File::open(new_archive).expect("open")).is_ok(),
                "whole by now"
            );
            Err(MutationError::Cancelled)
        }
    }
    let fixture = Fixture::new(&build_zip(&[deflated("a.txt", "old")]));
    let before = std::fs::read(&fixture.zip).expect("read");
    let refused = apply(&fixture.zip, &fixture.edited("a.txt"), &No);
    assert!(matches!(refused, Err(MutationError::Cancelled)));
    assert_eq!(std::fs::read(&fixture.zip).expect("read"), before);
    let left: Vec<_> = std::fs::read_dir(&*fixture.dir).expect("list").flatten().collect();
    assert_eq!(left.len(), 2, "the zip and the snapshot, no temp");
}
