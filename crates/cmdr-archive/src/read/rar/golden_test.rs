//! Holds the RAR reader to the goldens: every RAR 5 fixture lists exactly like
//! its golden (paths after sanitizing, kinds, sizes, mtimes, modes, encryption),
//! every entry this reader can serve reads byte-identical to the golden's
//! SHA-256, and every entry it can't refuses typed.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use cmdr_fs::rt::Runtime;

use super::super::error::ArchiveError;
use super::super::format::ArchiveFormat;
use super::super::index::ArchiveIndex;
use super::super::name::{SanitizedName, sanitize_entry_name};
use super::super::source::ArchiveByteSource;
use super::golden::{Golden, GoldenEntry, GoldenSize, all_goldens, error_kind, fixture_source, sha256_hex};

/// Header-encrypted archives, which need the password just to list and which
/// this reader can't decrypt yet: they refuse `Unsupported`, never `Encrypted`
/// (that would open a password prompt whose answer loops back to it).
const HEADER_ENCRYPTED: &[&str] = &["cmdr5_header_encrypted.rar", "rar5_encrypted_filenames.rar"];

/// Fixtures whose every member is stored (`rar -m0`, or the patches made from
/// one): each regular file in them must read, not merely refuse.
const ALL_STORED: &[&str] = &[
    "cmdr5_basic.rar",
    "cmdr5_blake2_stored.rar",
    "cmdr5_links.rar",
    "cmdr5_names.rar",
    "cmdr5_volumes.part1.rar",
    "patched5_dotdot.rar",
    "patched5_duplicate.rar",
    "patched5_hardlink_later.rar",
    "patched5_hardlink_self.rar",
    "patched5_hardlink_to_symlink.rar",
    "rar5_stored.rar",
];

fn rar5_goldens() -> Vec<Golden> {
    all_goldens().into_iter().filter(|g| g.format == "rar5").collect()
}

/// Opens a golden's fixture the way the app would, with the golden's password.
fn parse(golden: &Golden) -> (Result<ArchiveIndex, ArchiveError>, Arc<dyn ArchiveByteSource>) {
    let source = fixture_source(&golden.fixture);
    let parsed = ArchiveIndex::parse(Arc::clone(&source), ArchiveFormat::Rar, golden.password.as_deref());
    (parsed, source)
}

/// The golden's entries keyed by sanitized path, the later of two duplicates
/// winning (as the tree keeps it), plus the raw names the sanitizer refuses.
fn expected_tree(golden: &Golden) -> (BTreeMap<String, GoldenEntry>, BTreeSet<String>) {
    let mut kept = BTreeMap::new();
    let mut quarantined = BTreeSet::new();
    for entry in &golden.entries {
        match sanitize_entry_name(&entry.path) {
            SanitizedName::Accepted(path) => {
                kept.insert(path, entry.clone());
            }
            SanitizedName::Quarantined(_) => {
                quarantined.insert(entry.path.clone());
            }
        }
    }
    (kept, quarantined)
}

/// Every node the index holds, by path.
fn index_paths(index: &ArchiveIndex) -> Vec<String> {
    let mut out = Vec::new();
    let mut pending = vec![String::new()];
    while let Some(dir) = pending.pop() {
        for node in index.list(&dir).unwrap_or_default() {
            if node.is_dir {
                pending.push(node.path.clone());
            }
            out.push(node.path);
        }
    }
    out
}

async fn read_all(
    index: &ArchiveIndex,
    source: Arc<dyn ArchiveByteSource>,
    path: &str,
    password: Option<&str>,
) -> Result<Vec<u8>, ArchiveError> {
    let mut reader = index.open_read(path, source, password, &Runtime::current())?;
    let mut out = Vec::new();
    while let Some(chunk) = reader.next_chunk().await {
        out.extend_from_slice(&chunk?);
    }
    Ok(out)
}

#[test]
fn every_rar5_fixture_lists_exactly_like_its_golden() {
    let mut listed = 0;
    let mut failures = Vec::new();
    for golden in rar5_goldens() {
        let checked = std::panic::catch_unwind(|| check_listing(&golden));
        match checked {
            Ok(true) => listed += 1,
            Ok(false) => {}
            Err(panic) => failures.push(
                panic
                    .downcast_ref::<String>()
                    .cloned()
                    .unwrap_or_else(|| golden.fixture.clone()),
            ),
        }
    }
    assert!(
        failures.is_empty(),
        "{} fixtures differ from their goldens:\n{}",
        failures.len(),
        failures.join("\n")
    );
    // 63 RAR 5 sets: 46 list, 15 must fail as a whole, and the two
    // header-encrypted ones refuse until they decrypt.
    assert_eq!(listed, 46, "RAR 5 fixtures listed exactly like their golden");
}

/// Checks one golden's listing; `false` when the archive is meant to refuse.
fn check_listing(golden: &Golden) -> bool {
    {
        let (parsed, _) = parse(golden);
        let fixture = &golden.fixture;
        if let Some(want) = &golden.error {
            let err = parsed.expect_err(fixture);
            assert_eq!(error_kind(&err), want, "{fixture}: {err}");
            return false;
        }
        if HEADER_ENCRYPTED.contains(&fixture.as_str()) {
            let err = parsed.expect_err(fixture);
            assert!(matches!(err, ArchiveError::Unsupported(_)), "{fixture}: {err:?}");
            return false;
        }
        let index = parsed.unwrap_or_else(|e| panic!("{fixture}: {e}"));
        let (expected, quarantined) = expected_tree(golden);
        let multi_volume = !golden.volumes.is_empty();

        for path in index_paths(&index) {
            let node = index.get(&path).expect("listed node");
            let Some(want) = expected.get(&path) else {
                // A directory the tree synthesized from deeper paths.
                assert!(node.is_dir, "{fixture}: {path} isn't in the golden");
                continue;
            };
            assert_eq!(node.is_dir, want.is_dir, "{fixture}: {path} is_dir");
            assert_eq!(node.is_symlink, want.is_symlink, "{fixture}: {path} is_symlink");
            assert_eq!(node.encrypted, want.encrypted, "{fixture}: {path} encrypted");
            assert_eq!(node.modified, want.mtime, "{fixture}: {path} mtime");
            if !want.is_dir {
                // Directory modes aren't carried by the tree (it synthesizes
                // most of its directories).
                // A recorded `0o000` reads as "no mode", as tar and 7z read
                // it: no one means to extract a file nobody can open.
                let want_mode = want.mode.filter(|bits| *bits != 0);
                assert_eq!(node.mode, want_mode, "{fixture}: {path} mode");
            }
            match want.size {
                GoldenSize::Known(size) => assert_eq!(node.size, Some(size), "{fixture}: {path} size"),
                // Unknown lists as zero until a decoder can tell.
                GoldenSize::Unknown => assert_eq!(node.size, Some(0), "{fixture}: {path} size"),
                GoldenSize::Absent => assert_eq!(node.size, None, "{fixture}: {path} size"),
            }
        }
        // Every golden file is in the tree: a single volume in full; a
        // multi-volume set's first part lists only what it holds.
        let files_listed = expected
            .iter()
            .filter(|(path, want)| !want.is_dir && index.get(path).is_some())
            .count();
        let files_expected = expected.values().filter(|want| !want.is_dir).count();
        if multi_volume {
            assert!(files_listed > 0, "{fixture}: the first part lists nothing");
        } else {
            assert_eq!(files_listed, files_expected, "{fixture}: files missing from the tree");
            for (path, want) in &expected {
                assert!(
                    index.get(path).is_some_and(|n| n.is_dir == want.is_dir),
                    "{fixture}: {path}"
                );
            }
        }
        let refused: BTreeSet<String> = index.quarantined().iter().map(|(name, _)| name.clone()).collect();
        assert_eq!(refused, quarantined, "{fixture}: quarantined names");
        true
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn every_readable_rar5_entry_matches_its_golden_and_the_rest_refuse_typed() {
    let mut verified = 0;
    let mut refused = 0;
    for golden in rar5_goldens() {
        let fixture = &golden.fixture;
        let (Ok(index), source) = parse(&golden) else {
            continue;
        };
        let (expected, _) = expected_tree(&golden);
        for (path, want) in &expected {
            if want.is_dir || want.is_symlink || index.get(path).is_none() {
                continue;
            }
            match read_all(&index, Arc::clone(&source), path, golden.password.as_deref()).await {
                Ok(bytes) => {
                    assert_eq!(want.error, None, "{fixture}: {path} read, but the golden says it fails");
                    let sha = want.sha256.as_deref().expect("a readable entry has content");
                    assert_eq!(sha256_hex(&bytes), sha, "{fixture}: {path} content");
                    verified += 1;
                }
                Err(err) => {
                    let kind = error_kind(&err);
                    let as_golden = want.error.as_deref() == Some(kind);
                    // Compressed, encrypted, and split entries refuse
                    // `Unsupported` until their decoder lands; a fixture made
                    // all-stored has no such entry.
                    let not_yet = kind == "Unsupported" && !ALL_STORED.contains(&fixture.as_str())
                        || kind == "Unsupported" && !golden.volumes.is_empty();
                    assert!(as_golden || not_yet, "{fixture}: {path} refused {err:?}");
                    refused += 1;
                }
            }
        }
    }
    // A floor that only rises: every entry a later decoder learns to serve
    // moves from `refused` to `verified`.
    assert!(
        verified >= 57,
        "read byte-identical: {verified} (refused typed: {refused})"
    );
}

/// The duplicate-name fixture serves the LATER entry, the one the tree keeps,
/// through a single read and a folder copy alike.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_duplicated_name_serves_the_later_entry_through_both_routes() {
    let golden = rar5_goldens()
        .into_iter()
        .find(|g| g.fixture == "patched5_duplicate.rar")
        .expect("the duplicate fixture");
    let later = golden
        .entries
        .iter()
        .rfind(|e| e.path == "dups/one.txt")
        .expect("later");
    let earlier = golden
        .entries
        .iter()
        .find(|e| e.path == "dups/one.txt")
        .expect("earlier");
    assert_ne!(later.sha256, earlier.sha256, "the fixture's two entries differ");
    let (index, source) = parse(&golden);
    let index = index.expect("parse");

    let single = read_all(&index, Arc::clone(&source), "dups/one.txt", None)
        .await
        .expect("read");
    assert_eq!(Some(sha256_hex(&single)), later.sha256);

    let mut extract = index.open_subtree_extract("dups", source, None, &Runtime::current());
    let member = extract.next_member().await.expect("member").expect("one member");
    assert_eq!(member.inner_path, "dups/one.txt");
    let mut bytes = Vec::new();
    while let Some(chunk) = extract.next_chunk().await.expect("chunk") {
        bytes.extend_from_slice(&chunk);
    }
    assert_eq!(Some(sha256_hex(&bytes)), later.sha256);
    assert!(extract.next_member().await.expect("end").is_none(), "served once");
}

/// A RAR 4 archive refuses typed until its block parser lands.
#[test]
fn rar4_refuses_unsupported() {
    let rar4: Vec<Golden> = all_goldens().into_iter().filter(|g| g.format == "rar4").collect();
    assert!(rar4.len() > 10);
    for golden in rar4 {
        let err = parse(&golden).0.expect_err(&golden.fixture);
        assert!(
            matches!(err, ArchiveError::Unsupported(_)),
            "{}: {err:?}",
            golden.fixture
        );
    }
}

fn golden_named(fixture: &str) -> Golden {
    all_goldens()
        .into_iter()
        .find(|g| g.fixture == fixture)
        .unwrap_or_else(|| panic!("no golden for {fixture}"))
}

/// Every member of a one-pass extract, as `(path, content)` in delivery order.
async fn extract_all(
    index: &ArchiveIndex,
    source: Arc<dyn ArchiveByteSource>,
    root: &str,
) -> Result<Vec<(String, Vec<u8>)>, ArchiveError> {
    let mut extract = index.open_subtree_extract(root, source, None, &Runtime::current());
    let mut out = Vec::new();
    while let Some(member) = extract.next_member().await? {
        let mut bytes = Vec::new();
        while let Some(chunk) = extract.next_chunk().await? {
            bytes.extend_from_slice(&chunk);
        }
        out.push((member.inner_path, bytes));
    }
    Ok(out)
}

/// A folder copy serves a hard link after the pass, with its target's bytes,
/// and a symlink as nothing.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_folder_copy_serves_links_after_the_pass() {
    let golden = golden_named("cmdr5_links.rar");
    let (index, source) = parse(&golden);
    let members = extract_all(&index.expect("parse"), source, "links")
        .await
        .expect("extract");
    let order: Vec<&str> = members.iter().map(|(path, _)| path.as_str()).collect();
    assert_eq!(
        order,
        ["links/aaaa.txt", "links/zzzz.txt", "links/syml.txt", "links/hard.txt"]
    );
    let content = |path: &str| members.iter().find(|(p, _)| p == path).map(|(_, b)| sha256_hex(b));
    let target = golden
        .entries
        .iter()
        .find(|e| e.path == "links/aaaa.txt")
        .expect("target");
    assert_eq!(content("links/hard.txt"), target.sha256);
    assert_eq!(content("links/syml.txt"), Some(sha256_hex(b"")));
}

/// A folder holding a member this reader can't serve yet fails typed before
/// any member is delivered, ❌ never by skipping it.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_folder_copy_with_an_unservable_member_fails_typed_up_front() {
    let golden = golden_named("cmdr5_solid.rar");
    let (index, source) = parse(&golden);
    let err = extract_all(&index.expect("parse"), source, "docs")
        .await
        .expect_err("compressed members");
    assert!(matches!(err, ArchiveError::Unsupported(_)), "{err:?}");
}
