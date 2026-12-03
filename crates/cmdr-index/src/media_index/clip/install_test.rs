use std::io::Write;

use super::*;
use crate::media_index::clip::identity::{self, mark_current_for_test};

/// The weights a test tower's archive carries.
const WEIGHTS: &[u8] = b"pinned test weights";

/// Where an unpacked `.mlpackage` keeps its weights.
const PACKAGE_WEIGHTS: &str = "Data/com.apple.CoreML/weights/weight.bin";

/// A valid tower zip for `package_dir`: a manifest plus `weights` at the package's weights
/// path. Returns (path, the zip's sha).
fn make_tower_zip(dir: &Path, name: &str, package_dir: &str, weights: &[u8]) -> (PathBuf, String) {
    let zip_path = dir.join(name);
    {
        let file = std::fs::File::create(&zip_path).unwrap();
        let mut w = zip::ZipWriter::new(file);
        let opts = zip::write::SimpleFileOptions::default();
        w.start_file::<_, ()>(format!("{package_dir}/Manifest.json"), opts)
            .unwrap();
        w.write_all(b"{}").unwrap();
        w.start_file::<_, ()>(format!("{package_dir}/{PACKAGE_WEIGHTS}"), opts)
            .unwrap();
        w.write_all(weights).unwrap();
        w.finish().unwrap();
    }
    let sha = sha256_file(&zip_path).unwrap();
    (zip_path, sha)
}

/// A tower spec pinning `zip_sha` and the hash of `weights`, leaked so it lives as long as
/// the pinned table's `'static` entries.
fn spec(package_dir: &'static str, zip_sha: &str, weights: &[u8]) -> &'static ClipTowerSpec {
    Box::leak(Box::new(ClipTowerSpec {
        artifact: "test-tower.mlpackage.zip",
        url: "https://example.invalid/test-tower.zip",
        sha256: zip_sha.to_string().leak(),
        size_bytes: 1,
        package_dir,
        weights_sha256: sha256_hex(weights).leak(),
    }))
}

/// A compiled tower dir holding `weights`, the way Core ML lays out an `.mlmodelc`.
fn make_compiled(model_dir: &Path, tower: &ClipTowerSpec, weights: &[u8]) {
    let dir = compiled_path(model_dir, tower).join("weights");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("weight.bin"), weights).unwrap();
}

/// Make a fake tower directory (`.mlpackage` or `.mlmodelc`) with one file inside.
fn make_dir(path: &Path) {
    std::fs::create_dir_all(path).unwrap();
    std::fs::write(path.join("weights.bin"), b"x").unwrap();
}

#[test]
fn sha256_hex_is_the_known_empty_hash() {
    // The SHA-256 of the empty input — a fixed, well-known vector.
    assert_eq!(
        sha256_hex(b""),
        "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
    );
}

#[test]
fn a_correct_checksum_verifies_and_a_wrong_one_is_rejected() {
    let dir = tempfile::tempdir().unwrap();
    let (zip_path, sha) = make_tower_zip(dir.path(), "ok.zip", "clip-image.mlpackage", WEIGHTS);
    assert!(verify_checksum(&zip_path, &sha).is_ok());
    let mut wrong: Vec<char> = sha.chars().collect();
    wrong[0] = if wrong[0] == 'a' { 'b' } else { 'a' };
    let wrong: String = wrong.into_iter().collect();
    assert!(matches!(
        verify_checksum(&zip_path, &wrong),
        Err(InstallError::ChecksumMismatch { .. })
    ));
}

#[test]
fn a_truncated_download_never_installs() {
    // Install must verify BEFORE unpacking, so a truncated archive (whose bytes don't
    // match the pinned hash) is rejected and NOTHING is extracted.
    let dir = tempfile::tempdir().unwrap();
    let (zip_path, full_sha) = make_tower_zip(dir.path(), "full.zip", "clip-image.mlpackage", WEIGHTS);
    let tower = spec("clip-image.mlpackage", &full_sha, WEIGHTS);
    let full = std::fs::read(&zip_path).unwrap();
    std::fs::write(&zip_path, &full[..full.len() / 2]).unwrap();
    let dest = dir.path().join("staging");
    assert!(
        install_tower(&zip_path, tower, &dest).is_err(),
        "a truncated archive must not install"
    );
    assert!(
        !dest.join("clip-image.mlpackage").exists(),
        "nothing is unpacked when the checksum fails"
    );
}

#[test]
fn install_tower_unpacks_a_verified_zip_and_records_its_identity() {
    let dir = tempfile::tempdir().unwrap();
    let (zip_path, sha) = make_tower_zip(dir.path(), "good.zip", "clip-image.mlpackage", WEIGHTS);
    let tower = spec("clip-image.mlpackage", &sha, WEIGHTS);
    let dest = dir.path().join("staging");
    install_tower(&zip_path, tower, &dest).expect("verified zip installs");
    assert!(dest.join("clip-image.mlpackage/Manifest.json").exists());
    assert_eq!(
        identity::tower_identity(&dest, tower).as_deref(),
        Some(tower.weights_sha256),
        "the marker names the weights just unpacked"
    );
}

/// The archive verified but holds other weights than the pin says: refused, so a swap
/// never installs a model that would read as outdated forever.
#[test]
fn a_staged_tower_whose_weights_miss_the_pin_is_refused() {
    let dir = tempfile::tempdir().unwrap();
    let (zip_path, sha) = make_tower_zip(dir.path(), "odd.zip", "clip-image.mlpackage", b"other weights");
    let tower = spec("clip-image.mlpackage", &sha, WEIGHTS);
    let dest = dir.path().join("staging");
    assert!(matches!(
        install_tower(&zip_path, tower, &dest),
        Err(InstallError::WeightsMismatch { .. })
    ));
    assert!(!dest.join("clip-image.mlpackage").exists(), "nothing stays staged");
}

#[test]
fn a_placeholder_hash_refuses_to_install() {
    let dir = tempfile::tempdir().unwrap();
    let (zip_path, _sha) = make_tower_zip(dir.path(), "x.zip", "clip-image.mlpackage", b"x");
    assert!(matches!(
        verify_checksum(&zip_path, PLACEHOLDER_SHA),
        Err(InstallError::NotConfigured)
    ));
}

#[test]
fn each_tower_maps_to_its_pinned_spec() {
    assert_eq!(CLIP_TOWERS.len(), 2, "the two roles cover every pinned tower");
    assert_eq!(ClipTower::Image.spec().package_dir, "clip-image.mlpackage");
    assert_eq!(ClipTower::Text.spec().package_dir, "clip-text.mlpackage");
}

// ── An install from before identity markers ───────────────────────────────

/// An unmarked install that holds the pinned weights is recognized by hashing them once,
/// gets its marker, and needs no download.
#[test]
fn an_unmarked_install_of_the_pinned_weights_needs_no_download() {
    let dir = tempfile::tempdir().unwrap();
    let data_dir = dir.path();
    let model_dir = clip_model_dir(data_dir);
    let tower = spec("clip-image.mlpackage", &"a".repeat(64), WEIGHTS);
    make_compiled(&model_dir, tower, WEIGHTS);

    let fetch = downloads_for(data_dir, vec![tower]).unwrap();

    assert!(fetch.is_empty(), "the pinned weights are already on disk");
    assert_eq!(
        std::fs::read_to_string(identity::marker_path(&model_dir, tower)).unwrap(),
        tower.weights_sha256,
        "the hash is cached as the marker, so it's paid once"
    );
}

/// Regression: an older model under the same dir names read as the pinned one, so the app
/// never offered the upgrade and stamped the old model's embeddings with the new model's
/// id. It keeps working (installed), but it's recognized as older and fetched.
#[test]
fn an_unmarked_older_install_keeps_working_and_is_fetched_anew() {
    let dir = tempfile::tempdir().unwrap();
    let data_dir = dir.path();
    let model_dir = clip_model_dir(data_dir);
    let tower = spec("clip-image.mlpackage", &"a".repeat(64), WEIGHTS);
    make_compiled(&model_dir, tower, b"older weights");

    assert!(identity::is_present(&model_dir, tower), "the older model still serves");
    assert_eq!(
        identity::tower_identity(&model_dir, tower),
        Some(sha256_hex(b"older weights")),
        "it's known by its own weights"
    );
    assert_eq!(
        downloads_for(data_dir, vec![tower]).unwrap().len(),
        1,
        "the pinned one is fetched"
    );
}

// ── Staging and the swap ──────────────────────────────────────────────────

/// A download stages beside the live model without touching it; the install that completes
/// the set swaps the new towers in under the swap lock, retires the old files, and moves
/// the generation on so a loaded tower reloads.
#[test]
fn staging_leaves_the_live_install_alone_until_the_set_is_complete() {
    let dir = tempfile::tempdir().unwrap();
    let data_dir = dir.path();
    let model_dir = clip_model_dir(data_dir);
    let (image_zip, image_sha) = make_tower_zip(dir.path(), "image.zip", "clip-image.mlpackage", WEIGHTS);
    let (text_zip, text_sha) = make_tower_zip(dir.path(), "text.zip", "clip-text.mlpackage", b"text weights");
    let image = spec("clip-image.mlpackage", &image_sha, WEIGHTS);
    let text = spec("clip-text.mlpackage", &text_sha, b"text weights");
    make_compiled(&model_dir, image, b"older weights");
    make_compiled(&model_dir, text, b"older text weights");
    let older = sha256_hex(b"older weights");

    let fetch = downloads_for(data_dir, vec![image, text]).unwrap();
    assert_eq!(fetch.len(), 2);
    let before = identity::GENERATION.load(std::sync::atomic::Ordering::Acquire);

    std::fs::copy(&image_zip, &fetch[0].destination).unwrap();
    fetch[0].install().expect("stages");
    assert_eq!(
        identity::tower_identity(&model_dir, image),
        Some(older),
        "one staged tower leaves the live model serving"
    );

    std::fs::copy(&text_zip, &fetch[1].destination).unwrap();
    fetch[1].install().expect("stages and swaps");

    for tower in [image, text] {
        assert_eq!(
            identity::tower_identity(&model_dir, tower).as_deref(),
            Some(tower.weights_sha256),
            "the pinned tower is live"
        );
        assert!(
            !compiled_path(&model_dir, tower).exists(),
            "the older compiled model is retired"
        );
        assert!(package_path(&model_dir, tower).join(PACKAGE_WEIGHTS).exists());
    }
    assert!(
        identity::GENERATION.load(std::sync::atomic::Ordering::Acquire) > before,
        "loaded towers reload"
    );
    assert!(!data_dir.join("clip-model.staging").exists(), "staging is cleaned up");
    assert!(
        downloads_for(data_dir, vec![image, text]).unwrap().is_empty(),
        "nothing left to fetch"
    );
}

// ── M5a: is_installed is package-OR-compiled, and the reclaim/fallback fs helpers ──

#[test]
fn is_installed_accepts_either_the_package_or_the_compiled_model() {
    let dir = tempfile::tempdir().unwrap();
    let data_dir = dir.path();
    let model_dir = clip_model_dir(data_dir);
    assert!(!is_installed(data_dir), "nothing on disk ⇒ not installed");

    // Only the compiled `.mlmodelc` for BOTH towers (the post-reclaim steady state).
    for t in CLIP_TOWERS {
        make_dir(&compiled_path(&model_dir, t));
        mark_current_for_test(&model_dir, t);
    }
    assert!(
        is_installed(data_dir),
        "compiled-only reads as installed (package reclaimed)"
    );

    // Dropping one compiled model (the OS-upgrade-invalidated fallback) flips it off.
    drop_compiled(&model_dir, &CLIP_TOWERS[0]).unwrap();
    assert!(!is_installed(data_dir), "a missing tower ⇒ not installed ⇒ re-download");

    // The freshly-downloaded `.mlpackage` (before any compile) also reads as installed.
    make_dir(&package_path(&model_dir, &CLIP_TOWERS[0]));
    assert!(is_installed(data_dir), "package-only also reads as installed");
}

#[test]
fn reclaim_removes_the_package_only_after_a_compile_exists() {
    let dir = tempfile::tempdir().unwrap();
    let model_dir = clip_model_dir(dir.path());
    let tower = &CLIP_TOWERS[0];

    // Package present, no compiled model yet ⇒ reclaim is a no-op (never delete the
    // source before a verified compile).
    make_dir(&package_path(&model_dir, tower));
    assert!(
        !reclaim_source_package(&model_dir, tower).unwrap(),
        "no compile ⇒ keep source"
    );
    assert!(package_path(&model_dir, tower).is_dir(), "package still there");

    // Once the compiled model exists, reclaim deletes the source and keeps the compiled.
    make_dir(&compiled_path(&model_dir, tower));
    assert!(
        reclaim_source_package(&model_dir, tower).unwrap(),
        "compiled ⇒ source reclaimed"
    );
    assert!(!package_path(&model_dir, tower).is_dir(), "source `.mlpackage` gone");
    assert!(compiled_path(&model_dir, tower).is_dir(), "compiled `.mlmodelc` kept");

    // Idempotent: with the source already gone, a second reclaim is a no-op.
    assert!(
        !reclaim_source_package(&model_dir, tower).unwrap(),
        "nothing left to reclaim"
    );
}
