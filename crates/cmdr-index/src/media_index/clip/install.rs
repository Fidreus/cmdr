//! On-demand CLIP model install: download → SHA-256 verify → zip unpack → gate. The
//! host carries the bytes (it owns the HTTP stack and the progress reporting); which
//! artifacts, what they must hash to, and where they unpack all live here.
//!
//! Distinct from the GGUF two-flag gate: Core ML models ship as `.mlpackage` DIRECTORY
//! bundles (zipped), so this adds a generic zip extractor and — unlike `ai/`'s size-only
//! check — a **checksum** verify. The bytes at the download URL must match the SHA-256
//! pinned in [`CLIP_TOWERS`] exactly, or install refuses: a truncated or tampered
//! download is never unpacked, so a half-model can never load and mis-embed (data safety).
//!
//! The app ships nothing; it downloads the two towers on demand and compiles each
//! `.mlpackage` to `.mlmodelc` on-device at first use (`.mlmodelc` is OS-version-specific
//! — never bundle a prebuilt one). The towers are produced by the out-of-tree conversion
//! script (`apps/desktop/scripts/convert-clip-model/`).

use std::path::{Path, PathBuf};

use sha2::{Digest, Sha256};

/// The CLIP model identifier baked into the provenance stamp. A change here (a new model)
/// bumps every row's `clip_stamp` and re-embeds (the two-part staleness contract).
pub(crate) const CLIP_MODEL_ID: &str = "openai-clip-vit-b32-img8p";

/// One downloadable tower: the artifact name, its pinned download URL, the byte size, and
/// the SHA-256 of the zip the [conversion script](../../../../scripts/convert-clip-model)
/// produced. The hash + size are the exact values the script printed; install verifies the
/// download against them, so the bytes at `url` MUST match (a mismatch refuses to install).
///
/// The artifacts must be uploaded to `url` (David-only — agents never upload). Until an
/// artifact is live at its URL, a download fails and the feature stays gated off; the
/// pinned hash still guarantees that whatever downloads is exactly the converted bytes.
pub(crate) struct ClipTowerSpec {
    /// The artifact/zip filename (also the `.mlpackage` dir name once unpacked).
    pub(crate) artifact: &'static str,
    /// The pinned download URL.
    pub(crate) url: &'static str,
    /// The lowercase hex SHA-256 of the zip (from the conversion script's output).
    pub(crate) sha256: &'static str,
    /// The zip's byte size (for the honest download-size UI copy).
    pub(crate) size_bytes: u64,
    /// The `.mlpackage` directory name once unpacked (inside the model dir).
    pub(crate) package_dir: &'static str,
}

/// Which half of the CLIP model a tower is. The two towers load, verify, and reclaim their
/// source INDEPENDENTLY, so every path that means "the text one" names it instead of
/// indexing [`CLIP_TOWERS`] by position.
///
/// Gated like `towers` and `drop_compiled`, its only callers: naming a tower is something
/// the CoreML loader and the tower harness do, and both are `any(test, macOS)`. In a
/// non-test Linux lib build nothing reaches it, and the workspace denies `unused`.
#[cfg(any(test, target_os = "macos"))]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ClipTower {
    /// Embeds every enriched photo (enrichment runs it in a loop).
    Image,
    /// Encodes a typed search query (query time only).
    Text,
}

#[cfg(any(test, target_os = "macos"))]
impl ClipTower {
    /// This tower's pinned artifact spec. `each_tower_maps_to_its_pinned_spec` holds the
    /// two in step.
    pub(crate) fn spec(self) -> &'static ClipTowerSpec {
        match self {
            ClipTower::Image => &CLIP_TOWERS[0],
            ClipTower::Text => &CLIP_TOWERS[1],
        }
    }
}

/// The unfilled-hash sentinel: while a tower's `sha256` is this, install refuses (there is
/// no real artifact to verify against yet). Retained as the "not configured" guard even
/// though the real hashes are pinned below.
pub(crate) const PLACEHOLDER_SHA: &str = "0000000000000000000000000000000000000000000000000000000000000000";

/// The two towers the semantic-search feature needs: the image tower (enrichment embeds
/// every photo) and the text tower (query encoding). Hash + size are the conversion script's
/// printed output; install verifies the download against them.
///
/// **The image tower is 8-bit k-means palettized (M5b, verified 2026-07-23); the text tower
/// stays fp.** OpenAI CLIP ViT-B/32. Image tower: 8-bit weights, cosine min 0.9988 / mean
/// 0.9995 vs torch fp32 over a 50-image fixture, ~83 MB. Text tower: non-palettized fp (its
/// 8-bit Core ML inference is all-NaN — confirmed), cosine 1.0000, ~184 MB. Combined ~267 MB
/// (down from ~392 MB non-palettized; 6-bit on the image tower fell below the 0.99 gate at
/// min 0.957, so 8-bit is the floor). `CLIP_MODEL_ID` carries the `-img8p` suffix so this
/// model differs from the earlier non-palettized one and re-embeds. See the plan's M5b status
/// and `scripts/convert-clip-model/`.
///
/// Hosted on Hugging Face (`veszelovszki/cmdr-clip-vit-b32-coreml`, public); `resolve` URLs
/// 302-redirect to the CDN (reqwest follows) and honor Range requests (the resumable
/// download's 206 resume — byte-exact against the pinned hashes, unauthenticated; the text
/// tower verified 2026-07-16, the palettized image tower 2026-07-23). The hash guarantees
/// whatever downloads is exactly the converted, verified model.
pub(crate) const CLIP_TOWERS: &[ClipTowerSpec] = &[
    ClipTowerSpec {
        artifact: "clip-image.mlpackage.zip",
        url: "https://huggingface.co/veszelovszki/cmdr-clip-vit-b32-coreml/resolve/main/clip-image-p8.mlpackage.zip",
        sha256: "61ff585ef207495b435e57b4f73e353d11a1820358f8c6fc3155257fb2b7d396",
        size_bytes: 83_447_408,
        package_dir: "clip-image.mlpackage",
    },
    ClipTowerSpec {
        artifact: "clip-text.mlpackage.zip",
        url: "https://huggingface.co/veszelovszki/cmdr-clip-vit-b32-coreml/resolve/main/clip-text.mlpackage.zip",
        sha256: "d48091c587b32033920870dfb9db3d30866162e46f3e69d07e79df1a99e5d7d3",
        size_bytes: 183_694_108,
        package_dir: "clip-text.mlpackage",
    },
];

/// What a host needs to know to offer (or withhold) the model download. Every field is
/// derived from disk plus the pinned tower table; nothing here is user-facing prose.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ClipInstallState {
    /// Whether every tower is present on disk, so semantic search can run.
    pub installed: bool,
    /// Whether a real artifact is pinned at all. `false` means the model isn't published
    /// yet, so there is nothing to offer to download.
    pub configured: bool,
    /// The combined download size in bytes, for the honest "~X MB" copy.
    pub download_bytes: u64,
}

/// The CLIP model's install state under `data_dir`. Cheap: a few `is_dir` checks plus a
/// sum over the pinned table.
pub fn state(data_dir: &Path) -> ClipInstallState {
    ClipInstallState {
        installed: is_installed(data_dir),
        configured: CLIP_TOWERS.iter().all(|t| t.sha256 != PLACEHOLDER_SHA),
        download_bytes: CLIP_TOWERS.iter().map(|t| t.size_bytes).sum(),
    }
}

/// One artifact a host must fetch to install the model. The host owns the transfer (it
/// has the HTTP stack and the progress reporting); everything else — which artifacts,
/// what they must hash to, where they unpack — stays here.
///
/// Fetch [`url`](Self::url) into [`destination`](Self::destination), then call
/// [`install`](Self::install).
pub struct ClipDownload {
    /// The pinned URL to fetch.
    pub url: &'static str,
    /// Where the fetched bytes must land. Its parent directory already exists.
    pub destination: PathBuf,
    /// The tower this fetch installs.
    tower: &'static ClipTowerSpec,
    /// The model directory the tower unpacks into.
    model_dir: PathBuf,
}

impl ClipDownload {
    /// Install the fetched artifact: verify its checksum, unpack it into the model
    /// directory, and remove the intermediate archive. Blocking (a hash plus an
    /// extract), so run it off any latency-sensitive thread.
    ///
    /// Verify-before-unpack is the data-safety guarantee: a truncated or tampered
    /// download's bytes never reach the extractor, so a half-model can't be assembled
    /// and loaded. A failure leaves the archive in place for a retry.
    pub fn install(&self) -> Result<(), InstallError> {
        install_tower(
            &self.destination,
            self.tower.sha256,
            self.tower.package_dir,
            &self.model_dir,
        )?;
        let _ = std::fs::remove_file(&self.destination);
        Ok(())
    }
}

/// The artifacts a host must fetch to install the model under `data_dir`, in order, with
/// the model directory created. [`InstallError::NotConfigured`] when no real artifact is
/// pinned yet, so a host can't start a download that could never verify.
pub fn downloads(data_dir: &Path) -> Result<Vec<ClipDownload>, InstallError> {
    if CLIP_TOWERS.iter().any(|t| t.sha256 == PLACEHOLDER_SHA) {
        return Err(InstallError::NotConfigured);
    }
    let model_dir = clip_model_dir(data_dir);
    std::fs::create_dir_all(&model_dir)?;
    Ok(CLIP_TOWERS
        .iter()
        .map(|tower| ClipDownload {
            url: tower.url,
            destination: model_dir.join(tower.artifact),
            tower,
            model_dir: model_dir.clone(),
        })
        .collect())
}

/// Delete every on-disk CLIP model artifact under `data_dir`, so [`state`] reads as not
/// installed and the standard download flow refetches. Idempotent: nothing installed is
/// `Ok(())`. Does NOT touch the stored embeddings; pruning those is the scheduler's
/// `delete_clip_model`.
pub fn remove(data_dir: &Path) -> std::io::Result<()> {
    let model_dir = clip_model_dir(data_dir);
    if model_dir.exists() {
        cmdr_fs::dir_read::remove_dir_all(&model_dir)?;
    }
    Ok(())
}

/// A typed install failure. Never string-matched.
#[derive(Debug, thiserror::Error)]
pub enum InstallError {
    /// The downloaded bytes' SHA-256 didn't match the pinned hash — refuse to install
    /// (a truncated or tampered download). Carries the expected + actual for logging.
    #[error("CLIP model checksum mismatch (expected {expected}, got {actual})")]
    ChecksumMismatch {
        /// The pinned hash from [`CLIP_TOWERS`].
        expected: String,
        /// What the downloaded bytes actually hash to.
        actual: String,
    },
    /// The tower's pinned hash is still the placeholder (no real artifact uploaded yet).
    #[error("CLIP model artifact is not configured yet")]
    NotConfigured,
    /// A filesystem or zip-extraction error.
    #[error("CLIP model install io error: {0}")]
    Io(#[from] std::io::Error),
    /// The zip was structurally invalid.
    #[error("CLIP model archive invalid: {0}")]
    Zip(String),
}

/// The directory a volume-agnostic CLIP model install lives in, beside the app's other
/// model data. Both towers unpack here.
pub(crate) fn clip_model_dir(data_dir: &Path) -> PathBuf {
    data_dir.join("clip-model")
}

/// The lowercase hex SHA-256 of `bytes`.
#[cfg(test)]
pub(crate) fn sha256_hex(bytes: &[u8]) -> String {
    let mut hasher = Sha256::new();
    hasher.update(bytes);
    hex_lower(&hasher.finalize())
}

/// The lowercase hex SHA-256 of a file, streamed (never loads the whole archive into RAM).
pub(crate) fn sha256_file(path: &Path) -> Result<String, InstallError> {
    use std::io::Read;
    let mut file = std::fs::File::open(path)?;
    let mut hasher = Sha256::new();
    let mut buf = [0u8; 1 << 16];
    loop {
        let n = file.read(&mut buf)?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
    }
    Ok(hex_lower(&hasher.finalize()))
}

fn hex_lower(bytes: &[u8]) -> String {
    let mut s = String::with_capacity(bytes.len() * 2);
    for b in bytes {
        s.push(char::from_digit((b >> 4) as u32, 16).unwrap_or('0'));
        s.push(char::from_digit((b & 0xf) as u32, 16).unwrap_or('0'));
    }
    s
}

/// Verify `zip_path` against `expected` (lowercase hex SHA-256). `Ok(())` only on an exact
/// match — the gate that stops a truncated/tampered download from being unpacked. A
/// placeholder `expected` (no real artifact yet) is [`InstallError::NotConfigured`].
pub(crate) fn verify_checksum(zip_path: &Path, expected: &str) -> Result<(), InstallError> {
    if expected == PLACEHOLDER_SHA {
        return Err(InstallError::NotConfigured);
    }
    let actual = sha256_file(zip_path)?;
    if actual == expected {
        Ok(())
    } else {
        Err(InstallError::ChecksumMismatch {
            expected: expected.to_string(),
            actual,
        })
    }
}

/// Install one downloaded tower: verify the checksum FIRST, and only then unpack the zip
/// into `model_dir`. The verify-before-unpack order is the data-safety guarantee — a
/// truncated download's bytes never reach the extractor, so a half-model can't be
/// assembled and loaded.
pub(crate) fn install_tower(
    zip_path: &Path,
    expected_sha: &str,
    package_dir: &str,
    model_dir: &Path,
) -> Result<(), InstallError> {
    verify_checksum(zip_path, expected_sha)?;
    std::fs::create_dir_all(model_dir)?;
    // Whatever an earlier install left for this tower goes first, marker before files: a
    // crash past here reads as not installed, never as the new model. The stale compiled
    // `.mlmodelc` matters most, since the loader prefers it over a fresh source.
    let marker = marker_path_for(model_dir, package_dir);
    remove_if_present(&marker)?;
    let package = model_dir.join(package_dir);
    remove_dir_if_present(&package.with_extension("mlmodelc"))?;
    remove_dir_if_present(&package)?;
    unzip_into(zip_path, model_dir)?;
    // Written last and renamed into place, so the marker only ever names a complete unpack.
    let staged = marker.with_extension("sha256.partial");
    std::fs::write(&staged, expected_sha)?;
    std::fs::rename(&staged, &marker)?;
    Ok(())
}

fn remove_if_present(path: &Path) -> std::io::Result<()> {
    match std::fs::remove_file(path) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
        other => other,
    }
}

fn remove_dir_if_present(path: &Path) -> std::io::Result<()> {
    match std::fs::remove_dir_all(path) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
        other => other,
    }
}

/// Extract every entry of `zip_path` under `dest_dir`, rejecting any entry whose path would
/// escape `dest_dir` (a zip-slip guard). Directory bundles (`.mlpackage`) are recreated
/// verbatim.
pub(crate) fn unzip_into(zip_path: &Path, dest_dir: &Path) -> Result<(), InstallError> {
    let file = std::fs::File::open(zip_path)?;
    let mut archive = zip::ZipArchive::new(file).map_err(|e| InstallError::Zip(e.to_string()))?;
    for i in 0..archive.len() {
        let mut entry = archive.by_index(i).map_err(|e| InstallError::Zip(e.to_string()))?;
        // Reject absolute / `..` entries that would write outside dest (zip-slip).
        let Some(rel) = entry.enclosed_name() else {
            return Err(InstallError::Zip(format!(
                "unsafe archive entry: {}",
                String::from_utf8_lossy(entry.name_raw())
            )));
        };
        let out_path = dest_dir.join(rel);
        if entry.is_dir() {
            std::fs::create_dir_all(&out_path)?;
        } else {
            if let Some(parent) = out_path.parent() {
                std::fs::create_dir_all(parent)?;
            }
            let mut out = std::fs::File::create(&out_path)?;
            std::io::copy(&mut entry, &mut out)?;
        }
    }
    Ok(())
}

/// A tower's downloaded `.mlpackage` source directory inside the model dir.
pub(crate) fn package_path(model_dir: &Path, tower: &ClipTowerSpec) -> PathBuf {
    model_dir.join(tower.package_dir)
}

/// The marker recording which pinned artifact a tower was unpacked from: its zip's SHA-256,
/// written once the unpack completes.
pub(crate) fn marker_path(model_dir: &Path, tower: &ClipTowerSpec) -> PathBuf {
    marker_path_for(model_dir, tower.package_dir)
}

fn marker_path_for(model_dir: &Path, package_dir: &str) -> PathBuf {
    model_dir.join(format!("{package_dir}.sha256"))
}

/// Record `tower` as installed from its pinned artifact, for tests that fake an install
/// without a zip.
#[cfg(test)]
pub(crate) fn mark_current_for_test(model_dir: &Path, tower: &ClipTowerSpec) {
    std::fs::create_dir_all(model_dir).expect("create the model dir");
    std::fs::write(marker_path(model_dir, tower), tower.sha256).expect("write the marker");
}

/// A tower's compiled `.mlmodelc` directory (sibling of the `.mlpackage`). This is what the
/// worker actually loads; it's kept after the `.mlpackage` source is reclaimed (plan M5a).
pub(crate) fn compiled_path(model_dir: &Path, tower: &ClipTowerSpec) -> PathBuf {
    model_dir.join(tower.package_dir).with_extension("mlmodelc")
}

/// Whether both towers are present on disk — either as the downloaded `.mlpackage` source OR
/// as the compiled `.mlmodelc` (plan M5a). Cheap existence check the gate seeds from at
/// startup.
///
/// The either/or is the M5a reclaim: after a verified compile the ~550 MB combined
/// `.mlpackage` sources are deleted, leaving only the compiled models, and the feature must
/// still read as installed. If a compiled model later fails to load (an OS upgrade can
/// invalidate it) and no `.mlpackage` remains to recompile from, the load path deletes the
/// stale `.mlmodelc` (see `drop_compiled`, which is `cfg(any(test, macOS))` and so can't be
/// an intra-doc link here), flipping this back to `false` so the standard
/// download flow refetches the pinned zip.
pub(crate) fn is_installed(data_dir: &Path) -> bool {
    let dir = clip_model_dir(data_dir);
    CLIP_TOWERS.iter().all(|t| tower_is_current(&dir, t))
}

/// Whether `tower` under `model_dir` is THE pinned artifact: its marker names the pinned
/// zip's SHA-256, and its source or compiled model is on disk. A tower with no marker (an
/// install from before markers, or an interrupted one) or another artifact's marker is
/// stale: the loader refuses it, and the download flow replaces it.
pub(crate) fn tower_is_current(model_dir: &Path, tower: &ClipTowerSpec) -> bool {
    let pinned = std::fs::read_to_string(marker_path(model_dir, tower)).is_ok_and(|m| m.trim() == tower.sha256);
    pinned && (package_path(model_dir, tower).is_dir() || compiled_path(model_dir, tower).is_dir())
}

/// Delete a tower's downloaded `.mlpackage` source once its compiled `.mlmodelc` exists (plan
/// M5a): the compiled model is all the worker needs, so the source is dead weight. Returns
/// `Ok(true)` when it removed the source, `Ok(false)` when there was nothing to remove or no
/// compiled model yet (the source is NEVER removed before a verified compile). Best-effort —
/// an error is surfaced for logging, never fatal (keeping the package only costs disk).
///
/// macOS-only: its caller is the Core ML loader, and no other platform compiles a tower.
#[cfg(any(test, target_os = "macos"))]
pub(crate) fn reclaim_source_package(model_dir: &Path, tower: &ClipTowerSpec) -> std::io::Result<bool> {
    let package = package_path(model_dir, tower);
    if !compiled_path(model_dir, tower).is_dir() || !package.is_dir() {
        return Ok(false);
    }
    cmdr_fs::dir_read::remove_dir_all(&package)?;
    Ok(true)
}

/// Delete a tower's compiled `.mlmodelc` (plan M5a fallback): called when it failed to load
/// and no `.mlpackage` remains to recompile from, so [`is_installed`] flips back to `false`
/// and the standard download flow refetches the pinned zip. Best-effort.
///
/// macOS-only, for the same reason as [`reclaim_source_package`].
#[cfg(any(test, target_os = "macos"))]
pub(crate) fn drop_compiled(model_dir: &Path, tower: &ClipTowerSpec) -> std::io::Result<()> {
    let compiled = compiled_path(model_dir, tower);
    if compiled.is_dir() {
        cmdr_fs::dir_read::remove_dir_all(&compiled)?;
    }
    Ok(())
}

/// The CLIP provenance stamp for staleness (`media_status.clip_stamp`): the model id, the
/// image-tower artifact that produces every stored embedding, and the OS version, so a
/// model change, a different artifact, OR an OS upgrade (which recompiles `.mlmodelc` and
/// can drift ANE output) re-embeds. `None` unless the pinned towers are installed
/// ([`is_installed`]), so a stamp only ever names the artifact actually on disk.
pub(crate) fn installed_stamp(data_dir: &Path) -> Option<String> {
    is_installed(data_dir).then(|| clip_stamp_for(&os_version()))
}

/// Build the stamp string from an OS-version component (extracted for testing).
///
/// The `img=` component arrived with the pin markers: rows stamped before it may have
/// been embedded by an older image tower that a presence-only install check took for the
/// pinned one, so every one of them reads stale and re-embeds once.
fn clip_stamp_for(os: &str) -> String {
    let image_artifact = CLIP_TOWERS[0].sha256.get(..12).unwrap_or(CLIP_TOWERS[0].sha256);
    format!("clip;model={CLIP_MODEL_ID};img={image_artifact};os={os}")
}

/// The OS version component of the stamp. On macOS the real `major.minor.patch` (an OS
/// upgrade recompiles `.mlmodelc` and can drift ANE output, so it must re-embed); a fixed
/// token elsewhere (CLIP only runs on macOS anyway).
fn os_version() -> String {
    #[cfg(target_os = "macos")]
    {
        use objc2_foundation::NSProcessInfo;
        let v = NSProcessInfo::processInfo().operatingSystemVersion();
        format!("{}.{}.{}", v.majorVersion, v.minorVersion, v.patchVersion)
    }
    #[cfg(any(target_os = "linux", target_os = "windows"))]
    {
        "non-macos".to_string()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    /// A tiny valid zip containing one file, written to a temp path. Returns (path, sha).
    fn make_zip(dir: &Path, name: &str, body: &[u8]) -> (PathBuf, String) {
        let zip_path = dir.join(name);
        {
            let file = std::fs::File::create(&zip_path).unwrap();
            let mut w = zip::ZipWriter::new(file);
            w.start_file::<_, ()>(
                "clip-image.mlpackage/Manifest.json",
                zip::write::SimpleFileOptions::default(),
            )
            .unwrap();
            w.write_all(body).unwrap();
            w.finish().unwrap();
        }
        let sha = sha256_file(&zip_path).unwrap();
        (zip_path, sha)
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
        let (zip_path, sha) = make_zip(dir.path(), "ok.zip", b"hello model");
        // Exact match ⇒ Ok.
        assert!(verify_checksum(&zip_path, &sha).is_ok());
        // A single flipped hex digit ⇒ ChecksumMismatch, never Ok.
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
        // Pre-fix intent: install must verify BEFORE unpacking, so a truncated archive
        // (whose bytes don't match the pinned hash) is rejected and NOTHING is extracted.
        let dir = tempfile::tempdir().unwrap();
        let (zip_path, full_sha) = make_zip(dir.path(), "full.zip", b"the complete model bytes");
        // Truncate the file on disk to simulate an interrupted download.
        let full = std::fs::read(&zip_path).unwrap();
        std::fs::write(&zip_path, &full[..full.len() / 2]).unwrap();
        let model_dir = dir.path().join("clip-model");
        let result = install_tower(&zip_path, &full_sha, "clip-image.mlpackage", &model_dir);
        assert!(result.is_err(), "a truncated archive must not install");
        assert!(
            !model_dir.join("clip-image.mlpackage").exists(),
            "nothing is unpacked when the checksum fails"
        );
    }

    #[test]
    fn install_tower_unpacks_a_verified_zip() {
        let dir = tempfile::tempdir().unwrap();
        let (zip_path, sha) = make_zip(dir.path(), "good.zip", b"model weights");
        let model_dir = dir.path().join("clip-model");
        install_tower(&zip_path, &sha, "clip-image.mlpackage", &model_dir).expect("verified zip installs");
        assert!(
            model_dir.join("clip-image.mlpackage/Manifest.json").exists(),
            "the bundle is unpacked after a matching checksum"
        );
    }

    #[test]
    fn a_placeholder_hash_refuses_to_install() {
        let dir = tempfile::tempdir().unwrap();
        let (zip_path, _sha) = make_zip(dir.path(), "x.zip", b"x");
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

    #[test]
    fn the_stamp_carries_model_and_os() {
        let s = clip_stamp_for("15.1.0");
        assert!(s.contains(CLIP_MODEL_ID));
        assert!(s.contains("os=15.1.0"));
    }

    /// The stamp names the exact image-tower artifact that produces stored embeddings, so a
    /// row embedded by any other artifact (an older model left on disk by an install that
    /// predates the pin markers) reads CLIP-stale and re-embeds.
    #[test]
    fn the_stamp_names_the_pinned_image_tower_artifact() {
        let s = clip_stamp_for("15.1.0");
        let pinned = &ClipTower::Image.spec().sha256[..12];
        assert!(
            s.contains(&format!("img={pinned}")),
            "the stamp should name the image artifact: {s}"
        );
    }

    // ── "Installed" means THE pinned artifacts, not "some files with the right names" ──

    /// Regression: an install from before a model change kept its old `.mlmodelc` under the
    /// same directory names, so a presence check read it as the new model, never offered the
    /// download, and stamped the old model's embeddings with the new model's id.
    #[test]
    fn tower_dirs_without_the_pinned_marker_are_not_installed() {
        let dir = tempfile::tempdir().unwrap();
        let data_dir = dir.path();
        let model_dir = clip_model_dir(data_dir);
        for t in CLIP_TOWERS {
            make_dir(&compiled_path(&model_dir, t));
        }
        assert!(!is_installed(data_dir), "no marker ⇒ unknown model ⇒ not installed");
        assert_eq!(installed_stamp(data_dir), None, "an unknown model stamps nothing");

        // A marker for some other artifact is just as stale.
        for t in CLIP_TOWERS {
            std::fs::write(marker_path(&model_dir, t), "0123456789abcdef").unwrap();
        }
        assert!(!is_installed(data_dir), "another artifact's marker ⇒ not installed");

        for t in CLIP_TOWERS {
            mark_current_for_test(&model_dir, t);
        }
        assert!(is_installed(data_dir), "the pinned markers ⇒ installed");
        assert!(installed_stamp(data_dir).is_some());
    }

    /// Installing a tower drops whatever an earlier install left for it (above all a stale
    /// compiled `.mlmodelc`, which the loader would otherwise prefer over the new source)
    /// and records the artifact it unpacked.
    #[test]
    fn installing_a_tower_replaces_its_stale_artifacts_and_records_the_pin() {
        let dir = tempfile::tempdir().unwrap();
        let (zip_path, sha) = make_zip(dir.path(), "good.zip", b"new model weights");
        let model_dir = dir.path().join("clip-model");
        let stale_compiled = model_dir.join("clip-image.mlmodelc");
        make_dir(&stale_compiled);
        make_dir(&model_dir.join("clip-image.mlpackage"));

        install_tower(&zip_path, &sha, "clip-image.mlpackage", &model_dir).expect("verified zip installs");

        assert!(!stale_compiled.exists(), "the old compiled model is gone");
        assert!(
            !model_dir.join("clip-image.mlpackage/weights.bin").exists(),
            "the old source's files are gone"
        );
        assert!(model_dir.join("clip-image.mlpackage/Manifest.json").exists());
        assert_eq!(
            std::fs::read_to_string(model_dir.join("clip-image.mlpackage.sha256")).unwrap(),
            sha,
            "the marker names the artifact just unpacked"
        );
    }

    // ── M5a: is_installed is package-OR-compiled, and the reclaim/fallback fs helpers ──

    /// Make a fake tower directory (`.mlpackage` or `.mlmodelc`) with one file inside.
    fn make_dir(path: &Path) {
        std::fs::create_dir_all(path).unwrap();
        std::fs::write(path.join("weights.bin"), b"x").unwrap();
    }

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
}
