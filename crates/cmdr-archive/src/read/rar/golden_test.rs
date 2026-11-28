//! Holds the RAR reader to the goldens: every RAR 5 and RAR 4 fixture lists exactly like
//! its golden (paths after sanitizing, kinds, sizes, mtimes, modes, encryption),
//! every entry this reader can serve reads byte-identical to the golden's
//! SHA-256, and every entry it can't refuses typed.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use cmdr_fs::rt::Runtime;
use jiff::tz::TimeZone;

use super::super::error::ArchiveError;
use super::super::format::ArchiveFormat;
use super::super::index::ArchiveIndex;
use super::super::name::{SanitizedName, sanitize_entry_name};
use super::super::source::ArchiveByteSource;
use super::golden::{Golden, GoldenEntry, GoldenSize, all_goldens, error_kind, fixture_source, sha256_hex};

/// Header-encrypted archives, which need the password just to list: without it
/// they refuse `Encrypted` (the browse prompt), with a wrong one
/// `WrongPassword`, and with the golden's they list like any other.
const HEADER_ENCRYPTED: &[&str] = &[
    "cmdr4_header_encrypted.rar",
    "cmdr5_header_encrypted.rar",
    "rar4_encrypted_filenames.rar",
    "rar5_encrypted_filenames.rar",
    "rar_encryption_header.rar",
];

/// Opens a golden's fixture the way the app would, with the golden's password,
/// reading RAR 4's DOS times in UTC, the zone the goldens record them in.
fn parse(golden: &Golden) -> (Result<ArchiveIndex, ArchiveError>, Arc<dyn ArchiveByteSource>) {
    parse_with(golden, golden.password.as_deref())
}

fn parse_with(
    golden: &Golden,
    password: Option<&str>,
) -> (Result<ArchiveIndex, ArchiveError>, Arc<dyn ArchiveByteSource>) {
    let source = fixture_source(&golden.fixture);
    let parsed = super::parse_in(source.as_ref(), &TimeZone::UTC, password).and_then(ArchiveIndex::from_rar);
    (parsed, source)
}

/// The app's own entry point agrees with the zone-injected one above, apart from
/// the zone.
#[test]
fn the_app_entry_point_parses_like_the_test_one() {
    for name in ["cmdr5_basic.rar", "cmdr4_stored.rar"] {
        let source = fixture_source(name);
        let app = ArchiveIndex::parse(Arc::clone(&source), ArchiveFormat::Rar, None).expect("parse");
        let test = parse(&golden_named(name)).0.expect("parse");
        assert_eq!(index_paths(&app), index_paths(&test), "{name}");
    }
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
fn every_rar_fixture_lists_exactly_like_its_golden() {
    let mut listed = BTreeMap::<String, usize>::new();
    let mut failures = Vec::new();
    for golden in all_goldens() {
        let checked = std::panic::catch_unwind(|| check_listing(&golden));
        match checked {
            Ok(true) => *listed.entry(golden.format.clone()).or_default() += 1,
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
    // 67 RAR 5 sets: 52 list (two header-encrypted) and 15 must fail as a
    // whole. 34 RAR 4 sets: 29 list (three header-encrypted) and five must fail
    // as a whole.
    let count = |format: &str| listed.get(format).copied().unwrap_or(0);
    assert_eq!(count("rar5"), 52, "RAR 5 fixtures listed exactly like their golden");
    assert_eq!(count("rar4"), 29, "RAR 4 fixtures listed exactly like their golden");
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
            let locked = parse_with(golden, None).0.err();
            assert!(matches!(locked, Some(ArchiveError::Encrypted)), "{fixture}: {locked:?}");
            let wrong = parse_with(golden, Some("not_the_password")).0.err();
            assert!(
                matches!(wrong, Some(ArchiveError::WrongPassword)),
                "{fixture}: {wrong:?}"
            );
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
async fn every_readable_rar_entry_matches_its_golden_and_the_rest_refuse_typed() {
    let mut verified = 0;
    let mut refused = 0;
    for golden in all_goldens() {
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
                    // Split members, and solid members behind one, refuse
                    // `Unsupported` until multi-volume reads land; nothing
                    // else may.
                    let not_yet = kind == "Unsupported" && not_served_yet(&golden, path);
                    assert!(as_golden || not_yet, "{fixture}: {path} refused {err:?}");
                    refused += 1;
                }
            }
        }
    }
    // A floor that only rises: every entry a later reader learns to serve
    // moves from `refused` to `verified`.
    assert!(
        verified >= VERIFIED_FLOOR,
        "read byte-identical: {verified} (refused typed: {refused})"
    );
}

/// Every encrypted entry the golden password reads asks for the password
/// without one (`Encrypted`, the prompt) and refuses a wrong one
/// (`WrongPassword`, the retry), through a single read and a folder copy
/// alike. An entry the golden refuses with its own password keeps that
/// refusal: a cap or a cipher never turns into a prompt.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn every_encrypted_entry_asks_for_its_password_and_refuses_a_wrong_one() {
    let mut checked = 0;
    for golden in all_goldens() {
        let fixture = &golden.fixture;
        if golden.password.is_none() || !golden.entries.iter().any(|e| e.encrypted) {
            continue;
        }
        let (Ok(index), source) = parse(&golden) else {
            continue;
        };
        let (expected, _) = expected_tree(&golden);
        for (path, want) in &expected {
            if !want.encrypted || want.is_dir || want.is_symlink || index.get(path).is_none() {
                continue;
            }
            let refusal = |err: ArchiveError, fallback: &str| match want.error.as_deref() {
                Some(kind @ ("TooLarge" | "Unsupported")) => (error_kind(&err) == kind, err),
                _ => (error_kind(&err) == fallback, err),
            };
            let none = read_all(&index, Arc::clone(&source), path, None).await.expect_err(path);
            let (ok, err) = refusal(none, "Encrypted");
            assert!(ok, "{fixture}: {path} with no password: {err:?}");
            let wrong = read_all(&index, Arc::clone(&source), path, Some("not_the_password"))
                .await
                .expect_err(path);
            let (ok, err) = refusal(wrong, "WrongPassword");
            assert!(ok, "{fixture}: {path} with a wrong password: {err:?}");
            checked += 1;
        }
        let none = extract_all(&index, Arc::clone(&source), "", None)
            .await
            .expect_err(fixture);
        assert!(
            matches!(none, ArchiveError::Encrypted | ArchiveError::TooLarge(_)),
            "{fixture}: a folder copy with no password: {none:?}"
        );
        let wrong = extract_all(&index, source, "", Some("not_the_password"))
            .await
            .expect_err(fixture);
        assert!(
            matches!(wrong, ArchiveError::WrongPassword | ArchiveError::TooLarge(_)),
            "{fixture}: a folder copy with a wrong password: {wrong:?}"
        );
    }
    assert!(checked >= 30, "encrypted entries checked: {checked}");
}

/// Entries read byte-identical today, RAR 5 and RAR 4 together.
const VERIFIED_FLOOR: usize = 197;

/// Whether the entry the tree keeps at `path` (or a hard link's target) is one
/// this reader can't serve yet: split into the next volume, or in a solid group
/// behind a member that is.
fn not_served_yet(golden: &Golden, path: &str) -> bool {
    let source = fixture_source(&golden.fixture);
    let password = golden.password.as_deref();
    let (_, parsed) = super::parse_in(source.as_ref(), &TimeZone::UTC, password).expect("parsed once already");
    let entries = &parsed.0;
    let Some(mut index) = entries
        .iter()
        .rposition(|e| sanitize_entry_name(&e.name) == SanitizedName::Accepted(path.to_string()))
    else {
        return false;
    };
    if let super::entry::Kind::HardLink(Some(target)) = entries[index].kind {
        index = target;
    }
    let start = entries[index].group_start.unwrap_or(index);
    entries[start..=index].iter().any(|entry| entry.split_after)
}

/// The one-pass route agrees with single reads on every fixture: a whole-archive
/// folder copy delivers each servable file byte-identical to its golden, or, when
/// the archive holds a file it can't serve, fails typed before delivering any.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn every_fixture_copies_out_one_pass_like_its_golden() {
    let mut copied = 0;
    for golden in all_goldens() {
        let fixture = &golden.fixture;
        let (Ok(index), source) = parse(&golden) else {
            continue;
        };
        let (expected, _) = expected_tree(&golden);
        let mut all_servable = true;
        for (path, want) in &expected {
            if !want.is_dir && !want.is_symlink && index.get(path).is_some() {
                let read = read_all(&index, Arc::clone(&source), path, golden.password.as_deref()).await;
                all_servable &= read.is_ok();
            }
        }
        match extract_all(&index, source, "", golden.password.as_deref()).await {
            Ok(members) => {
                assert!(all_servable, "{fixture}: a one-pass copy served what a read refuses");
                for (path, bytes) in members {
                    let want = &expected[&path];
                    if !want.is_symlink {
                        assert_eq!(
                            want.sha256.as_deref(),
                            Some(sha256_hex(&bytes).as_str()),
                            "{fixture}: {path}"
                        );
                    }
                }
                copied += 1;
            }
            Err(err) => {
                assert!(!all_servable, "{fixture}: the one-pass copy refused {err:?}");
                assert!(
                    !matches!(err, ArchiveError::Io(_) | ArchiveError::NotFound(_)),
                    "{fixture}: {err:?}"
                );
            }
        }
    }
    assert!(copied >= 64, "archives copied out whole: {copied}");
}

/// The duplicate-name fixture serves the LATER entry, the one the tree keeps,
/// through a single read and a folder copy alike.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_duplicated_name_serves_the_later_entry_through_both_routes() {
    let golden = all_goldens()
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

/// Every committed golden is byte for byte what the oracle would write for it,
/// formatter layout included, so a regenerate over an unchanged tree is a no-op.
#[test]
fn every_golden_is_laid_out_the_way_the_oracle_writes_it() {
    let dir = std::path::Path::new(super::golden::FIXTURE_DIR);
    for entry in std::fs::read_dir(dir).expect("fixture dir") {
        let path = entry.expect("dir entry").path();
        if !path.to_string_lossy().ends_with(".expected.json") {
            continue;
        }
        let text = std::fs::read_to_string(&path).expect("read golden");
        let value: serde_json::Value = serde_json::from_str(&text).expect("parse golden");
        assert_eq!(super::golden::golden_text(&value), text, "{}", path.display());
    }
}

/// The `rar_headers` fuzz body holds its property on every real archive, RAR 5
/// and RAR 4: what the fuzzer mutates starts from inputs that pass.
#[test]
fn the_fuzz_body_holds_on_every_fixture() {
    for golden in all_goldens() {
        crate::fuzzing::rar_headers(&super::golden::fixture_bytes(&golden.fixture));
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
    password: Option<&str>,
) -> Result<Vec<(String, Vec<u8>)>, ArchiveError> {
    let mut extract = index.open_subtree_extract(root, source, password, &Runtime::current());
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
    let members = extract_all(&index.expect("parse"), source, "links", None)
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

/// A folder holding a member this reader can't serve yet (here a file split
/// into the next volume, at the end of a solid group whose other members read
/// fine) fails typed before any member is delivered, ❌ never by skipping it.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_folder_copy_with_an_unservable_member_fails_typed_up_front() {
    let golden = golden_named("rar5_multiarchive_solid.part01.rar");
    let (index, source) = parse(&golden);
    let index = index.expect("parse");
    assert!(read_all(&index, Arc::clone(&source), "test6.bin", None).await.is_ok());
    let err = extract_all(&index, source, "", None).await.expect_err("a split member");
    assert!(matches!(err, ArchiveError::Unsupported(_)), "{err:?}");
}
