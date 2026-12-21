//! Editing a DOCUMENT container keeps it a document: an EPUB's `mimetype` stays
//! the zip's first entry, STORED, with no extra field and its exact bytes, through
//! every edit (add by the lean append, mkdir, delete, rename, overwrite, and a
//! re-add after a delete). OCF requires that shape of an EPUB and ODF of an
//! OpenDocument file; a reader that finds anything else first may refuse the
//! book. The no-sidecars half needs real macOS xattrs, so it lives in
//! `mutator_apple_double_test.rs`.

use std::io::Read;
use std::path::{Path, PathBuf};

use super::*;
use crate::test_fixtures::{build_zip, deflated, stored};

const EPUB_MIMETYPE: &[u8] = b"application/epub+zip";

/// A minimal EPUB: `mimetype` first and stored, then the container, the
/// package, and two chapters, compressed as an EPUB writer would.
fn write_epub(dir: &Path) -> PathBuf {
    let path = dir.join("book.epub");
    let bytes = build_zip(&[
        stored("mimetype", EPUB_MIMETYPE),
        deflated("META-INF/container.xml", "<container/>"),
        deflated("OEBPS/content.opf", "<package/>"),
        deflated("OEBPS/ch1.xhtml", "<html>one</html>"),
        deflated("OEBPS/ch2.xhtml", "<html>two</html>"),
    ]);
    std::fs::write(&path, bytes).expect("write the epub");
    assert_mimetype_first(&path);
    path
}

fn bytes_add(inner_path: &str, content: &[u8]) -> AddEntry {
    AddEntry {
        inner_path: inner_path.to_string(),
        source: AddSource::Bytes(content.to_vec()),
    }
}

fn u16_at(bytes: &[u8], at: usize) -> u16 {
    u16::from_le_bytes([bytes[at], bytes[at + 1]])
}

fn u32_at(bytes: &[u8], at: usize) -> u32 {
    u32::from_le_bytes([bytes[at], bytes[at + 1], bytes[at + 2], bytes[at + 3]])
}

/// The OCF shape, read off the raw bytes the way a strict EPUB reader sniffs
/// them: the file opens with `mimetype`'s local header, stored, with no extra
/// field, and its data is the exact media type; its central record is the first
/// one too, with no extra field; and it's the only entry of that name.
fn assert_mimetype_first(path: &Path) {
    let bytes = std::fs::read(path).expect("read the epub");
    assert_eq!(&bytes[..4], b"PK\x03\x04", "a local header opens the file");
    assert_eq!(u16_at(&bytes, 8), 0, "mimetype is STORED");
    let name_len = usize::from(u16_at(&bytes, 26));
    assert_eq!(u16_at(&bytes, 28), 0, "mimetype's local header has no extra field");
    assert_eq!(&bytes[30..30 + name_len], b"mimetype", "mimetype is the first entry");
    let size = u32_at(&bytes, 22) as usize;
    assert_eq!(
        &bytes[30 + name_len..30 + name_len + size],
        EPUB_MIMETYPE,
        "its exact bytes"
    );

    let archive = ZipArchive::new(File::open(path).expect("open the epub")).expect("the epub parses");
    let central = usize::try_from(archive.central_directory_start()).expect("fits");
    assert_eq!(&bytes[central..central + 4], b"PK\x01\x02", "a central record");
    assert_eq!(
        u16_at(&bytes, central + 30),
        0,
        "mimetype's central record has no extra field"
    );
    let central_name_len = usize::from(u16_at(&bytes, central + 28));
    assert_eq!(&bytes[central + 46..central + 46 + central_name_len], b"mimetype");
    let twins = archive
        .file_names()
        .filter(|name| name.as_deref().is_ok_and(|name| name == "mimetype"))
        .count();
    assert_eq!(twins, 1, "one mimetype");
}

/// Every entry name, in the zip's order, and an entry's bytes.
fn names(path: &Path) -> Vec<String> {
    let mut archive = ZipArchive::new(File::open(path).expect("open")).expect("parses");
    (0..archive.len())
        .map(|i| archive.by_index(i).expect("entry").name().expect("a name").into_owned())
        .collect()
}

fn entry(path: &Path, name: &str) -> Vec<u8> {
    let mut archive = ZipArchive::new(File::open(path).expect("open")).expect("parses");
    let mut bytes = Vec::new();
    archive
        .by_name(name)
        .expect("the entry")
        .read_to_end(&mut bytes)
        .expect("read");
    bytes
}

/// Records which way the edit landed, so a test knows it exercised the path it
/// names.
#[derive(Default)]
struct Landing(std::sync::Mutex<Option<bool>>);

impl MutationHooks for Landing {
    fn on_landed(&self, rewrite: Option<TailRewrite>) {
        *self.0.lock().expect("not poisoned") = Some(rewrite.is_some());
    }
}

/// Applies `changeset` and answers whether it took the lean append.
fn apply_reporting(path: &Path, changeset: &Changeset) -> bool {
    let landing = Landing::default();
    apply(path, changeset, &landing).expect("the edit lands");
    landing
        .0
        .lock()
        .expect("not poisoned")
        .expect("the edit reported its landing")
}

#[test]
fn adding_a_chapter_appends_behind_a_mimetype_that_stays_first() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let epub = write_epub(tmp.path());
    let changeset = Changeset {
        adds: vec![bytes_add("OEBPS/ch3.xhtml", b"<html>three</html>")],
        mkdirs: vec!["OEBPS/images".into()],
        document: true,
        ..Default::default()
    };
    assert!(apply_reporting(&epub, &changeset), "an add takes the lean append");
    assert_mimetype_first(&epub);
    assert_eq!(entry(&epub, "OEBPS/ch3.xhtml"), b"<html>three</html>");
    assert!(names(&epub).contains(&"OEBPS/images/".to_string()));
}

#[test]
fn deleting_renaming_and_overwriting_a_chapter_keep_mimetype_first() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let epub = write_epub(tmp.path());

    let delete = Changeset {
        deletes: vec!["OEBPS/ch2.xhtml".into()],
        document: true,
        ..Default::default()
    };
    assert!(!apply_reporting(&epub, &delete), "a delete takes the full rewrite");
    assert_mimetype_first(&epub);
    assert!(!names(&epub).contains(&"OEBPS/ch2.xhtml".to_string()));

    let rename = Changeset {
        renames: vec![("OEBPS/ch1.xhtml".into(), "OEBPS/chapter1.xhtml".into())],
        document: true,
        ..Default::default()
    };
    assert!(!apply_reporting(&epub, &rename), "a rename takes the full rewrite");
    assert_mimetype_first(&epub);
    assert_eq!(entry(&epub, "OEBPS/chapter1.xhtml"), b"<html>one</html>");

    let overwrite = Changeset {
        adds: vec![bytes_add("OEBPS/content.opf", b"<package version=\"3.0\"/>")],
        replaced_files: vec!["OEBPS/content.opf".into()],
        document: true,
        ..Default::default()
    };
    assert!(
        !apply_reporting(&epub, &overwrite),
        "an overwrite takes the full rewrite"
    );
    assert_mimetype_first(&epub);
    assert_eq!(entry(&epub, "OEBPS/content.opf"), b"<package version=\"3.0\"/>");
    assert_eq!(names(&epub).len(), 4, "mimetype, container, package, one chapter");
}

/// Overwriting `mimetype` itself (a copy-in with Overwrite) writes the new one
/// FIRST and stored, though every other add lands after the kept entries, and
/// though it came from a local file, which an ordinary add dates with an extra
/// field.
#[test]
fn overwriting_mimetype_writes_the_new_one_first_and_stored() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let epub = write_epub(tmp.path());
    let source = tmp.path().join("mimetype");
    std::fs::write(&source, EPUB_MIMETYPE).expect("write the source");

    let changeset = Changeset {
        adds: vec![
            bytes_add("OEBPS/ch3.xhtml", b"<html>three</html>"),
            AddEntry {
                inner_path: "mimetype".into(),
                source: AddSource::LocalPath(source),
            },
        ],
        replaced_files: vec!["mimetype".into()],
        document: true,
        ..Default::default()
    };
    assert!(!apply_reporting(&epub, &changeset));
    assert_mimetype_first(&epub);
    assert_eq!(
        names(&epub).last().map(String::as_str),
        Some("OEBPS/ch3.xhtml"),
        "the other add lands last, as ever"
    );
}

/// A `mimetype` added to a zip that has none (an EPUB whose one was deleted)
/// goes first too, so even an edit that only adds takes the full rewrite: the
/// lean append can only add at the end.
#[test]
fn re_adding_a_deleted_mimetype_puts_it_back_first() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let epub = write_epub(tmp.path());
    let delete = Changeset {
        deletes: vec!["mimetype".into()],
        document: true,
        ..Default::default()
    };
    apply(&epub, &delete, &NoHooks).expect("the delete lands");
    assert_eq!(names(&epub)[0], "META-INF/container.xml");

    let re_add = Changeset {
        adds: vec![bytes_add("/mimetype/", EPUB_MIMETYPE)],
        document: true,
        ..Default::default()
    };
    assert!(!apply_reporting(&epub, &re_add), "only a rewrite can put it first");
    assert_mimetype_first(&epub);
    assert_eq!(names(&epub).len(), 5);
}

/// The rule follows the entry, not the flag: a zip the person added an
/// extension for (an OpenDocument `.odt` reads as a plain zip) keeps its
/// `mimetype` first the same way.
#[test]
fn a_plain_zip_s_root_mimetype_goes_first_too() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let epub = write_epub(tmp.path());
    let changeset = Changeset {
        adds: vec![bytes_add("mimetype", EPUB_MIMETYPE)],
        replaced_files: vec!["mimetype".into()],
        ..Default::default()
    };
    apply(&epub, &changeset, &NoHooks).expect("the edit lands");
    assert_mimetype_first(&epub);
}
