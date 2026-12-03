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

use super::identity;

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
    /// The lowercase hex SHA-256 of the tower's `weight.bin`: the installed-content
    /// identity (`identity.rs`), the same bytes in the source and the compiled model.
    pub(crate) weights_sha256: &'static str,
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
        weights_sha256: "b00aacd8c17fd0119dfd69715f3b8c8ee696bf8a17a6689ab7aacb941249bf14",
    },
    ClipTowerSpec {
        artifact: "clip-text.mlpackage.zip",
        url: "https://huggingface.co/veszelovszki/cmdr-clip-vit-b32-coreml/resolve/main/clip-text.mlpackage.zip",
        sha256: "d48091c587b32033920870dfb9db3d30866162e46f3e69d07e79df1a99e5d7d3",
        size_bytes: 183_694_108,
        package_dir: "clip-text.mlpackage",
        weights_sha256: "78ed8480752443da8e28dc1eeaa83e9fc47db9d13dc27e01c722228604312e05",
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
/// sum over the pinned table, so a status read on any thread can call it.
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
/// [`install`](Self::install). The install that completes the set swaps the new model in.
pub struct ClipDownload {
    /// The pinned URL to fetch.
    pub url: &'static str,
    /// Where the fetched bytes must land. Its parent directory already exists.
    pub destination: PathBuf,
    /// The pinned archive size: a file at [`destination`](Self::destination) this big is
    /// already fully fetched (a quit during install left it), so the host skips the
    /// transfer and [`install`](Self::install) verifies it.
    pub size_bytes: u64,
    /// The tower this fetch installs.
    tower: &'static ClipTowerSpec,
    /// The app data dir the model installs under (live and staging dirs derive from it).
    data_dir: PathBuf,
    /// The tower table this download was planned against; the swap waits for all of it.
    towers: Vec<&'static ClipTowerSpec>,
    /// Whether this fetch upgrades a model that was installed when it was planned. Such an
    /// upgrade only replaces a model that's still there: one the user deleted meanwhile stays
    /// deleted.
    replaces_live: bool,
}

impl ClipDownload {
    /// Stage the fetched artifact: verify its checksum, unpack it into the staging
    /// directory, check its weights are the pinned ones, and remove the intermediate
    /// archive. The live model keeps serving until every tower of the set is the pinned one,
    /// live or staged; the install that completes the set then swaps the staged towers in
    /// ([`recover_for`]). Blocking (hashes plus an extract), so run it off any
    /// latency-sensitive thread.
    ///
    /// Verify-before-unpack is the data-safety guarantee: a truncated or tampered
    /// download's bytes never reach the extractor, so a half-model can't be assembled
    /// and loaded. An archive that fails verification is deleted, since the download
    /// resumes by appending and the same bytes would fail again forever; an I/O failure
    /// leaves it for a retry.
    pub fn install(&self) -> Result<(), InstallError> {
        let model_dir = clip_model_dir(&self.data_dir);
        let staging = staging_dir(&self.data_dir);
        if self.replaces_live && !self.towers.iter().all(|t| identity::is_present(&model_dir, t)) {
            log::info!(target: "media_index", "the CLIP model was removed during its update; dropping the update");
            return Ok(discard_staging(&self.data_dir)?);
        }
        if let Err(e) = install_tower(&self.destination, self.tower, &staging) {
            if matches!(
                e,
                InstallError::ChecksumMismatch { .. } | InstallError::Zip(_) | InstallError::WeightsMismatch { .. }
            ) {
                let _ = std::fs::remove_file(&self.destination);
            }
            return Err(e);
        }
        let _ = std::fs::remove_file(&self.destination);
        recover_for(&self.data_dir, &self.towers)?;
        Ok(())
    }
}

/// The artifacts a host must fetch so the pinned model ends up installed under
/// `data_dir`: every tower that isn't already the pinned one, live or staged. Empty when
/// nothing needs fetching (an install from before identity markers that holds the pinned
/// weights needs nothing). [`InstallError::NotConfigured`] when no real artifact is pinned
/// yet. Runs [`recover`] first, so a swap an earlier run left half done is finished (or
/// rolled back) before anything is planned. Blocking: an unmarked tower is hashed once.
pub fn downloads(data_dir: &Path) -> Result<Vec<ClipDownload>, InstallError> {
    if CLIP_TOWERS.iter().any(|t| t.sha256 == PLACEHOLDER_SHA) {
        return Err(InstallError::NotConfigured);
    }
    downloads_for(data_dir, CLIP_TOWERS.iter().collect())
}

/// [`downloads`] over a given tower table (tests pass specs whose hashes they can produce).
pub(crate) fn downloads_for(
    data_dir: &Path,
    towers: Vec<&'static ClipTowerSpec>,
) -> Result<Vec<ClipDownload>, InstallError> {
    recover_for(data_dir, &towers)?;
    let model_dir = clip_model_dir(data_dir);
    let staging_dir = staging_dir(data_dir);
    let replaces_live = towers.iter().all(|t| identity::is_present(&model_dir, t));
    let planned: Vec<ClipDownload> = towers
        .iter()
        .copied()
        .filter(|t| !identity::is_pinned(&model_dir, t) && !identity::is_pinned(&staging_dir, t))
        .map(|tower| ClipDownload {
            url: tower.url,
            destination: staging_dir.join(tower.artifact),
            size_bytes: tower.size_bytes,
            tower,
            data_dir: data_dir.to_path_buf(),
            towers: towers.clone(),
            replaces_live,
        })
        .collect();
    if !planned.is_empty() {
        std::fs::create_dir_all(&staging_dir)?;
    }
    Ok(planned)
}

/// Bring the on-disk CLIP model to a consistent state, whatever an earlier run left: swap
/// in a complete verified staged set, put back a live tower a swap moved aside but never
/// replaced, and clear the leftovers once the live set is the pinned model. With semantic
/// search off it also drops any staged download, since no upgrade will finish it. Idempotent,
/// so the app runs it at launch and whenever semantic search turns off, and the planner runs
/// it before every plan. Returns how many towers it swapped in or restored. Blocking: an
/// unmarked tower is hashed once.
pub fn recover(data_dir: &Path) -> Result<usize, InstallError> {
    let changed = recover_for(data_dir, &CLIP_TOWERS.iter().collect::<Vec<_>>())?;
    if !crate::media_index::gate::semantic_search_enabled() {
        discard_staging(data_dir)?;
    }
    Ok(changed)
}

/// [`recover`] over a given tower table.
///
/// Under [`identity::swap_lock`], in order:
/// 1. **Commit**: when every tower is the pinned one, live or staged, and at least one is
///    staged, each staged tower swaps in (`swap_in_locked`). Only a complete set swaps, so
///    the two towers never come from different models.
/// 2. **Restore**: a tower missing from the live set (a swap stopped between moving the old
///    one aside and moving the new one in) comes back from `retired/`.
/// 3. The generation moves whenever either step touched the live set, even when a move
///    errored halfway, so a loaded tower never outlives its files.
///
/// Then, with the lock dropped, the staging dir (`retired/`, stray markers, partial
/// archives) goes once every live tower is the pinned one.
pub(crate) fn recover_for(data_dir: &Path, towers: &[&'static ClipTowerSpec]) -> Result<usize, InstallError> {
    let model_dir = clip_model_dir(data_dir);
    let staging = staging_dir(data_dir);
    let (live_pinned, changed) = {
        let _swap = identity::swap_lock();
        let pinned_in = |dir: &Path, t: &ClipTowerSpec| {
            identity::tower_identity_locked(dir, t).as_deref() == Some(t.weights_sha256)
        };
        let staged: Vec<&'static ClipTowerSpec> = towers.iter().copied().filter(|t| pinned_in(&staging, t)).collect();
        let complete = towers
            .iter()
            .all(|t| staged.iter().any(|s| std::ptr::eq(*s, *t)) || pinned_in(&model_dir, t));
        let mut changed = 0;
        let mut touched = false;
        let mut result = Ok(());
        if complete && !staged.is_empty() {
            touched = true;
            result = swap_in_locked(&model_dir, &staging, &staged, &mut changed);
        }
        if result.is_ok() {
            let before = changed;
            result = restore_locked(&model_dir, &staging, towers, &mut changed);
            touched |= changed > before || result.is_err();
        }
        if touched {
            identity::bump_generation();
            sync_dir(&model_dir);
            sync_dir(&staging);
        }
        result?;
        if changed > 0 {
            log::info!(target: "media_index", "CLIP model recovery swapped in or restored {changed} tower(s)");
        }
        (towers.iter().all(|t| pinned_in(&model_dir, t)), changed)
    };
    if live_pinned {
        remove_dir_if_present(&staging)?;
    }
    Ok(changed)
}

/// Swap each of `staged` into `model_dir`; the caller holds [`identity::swap_lock`]. Per
/// tower, every step leaves a state [`recover_for`] finishes: the live marker goes first (so
/// a marker never names files it doesn't describe), the live files move to `retired/`, then
/// the staged source moves in, and its marker last (so a live pinned marker only ever sits
/// beside the pinned weights). `changed` counts the towers that fully swapped.
fn swap_in_locked(
    model_dir: &Path,
    staging: &Path,
    staged: &[&'static ClipTowerSpec],
    changed: &mut usize,
) -> std::io::Result<()> {
    let retired = staging.join("retired");
    std::fs::create_dir_all(model_dir)?;
    std::fs::create_dir_all(&retired)?;
    for tower in staged {
        remove_if_present(&identity::marker_path(model_dir, tower))?;
        for live in [compiled_path(model_dir, tower), package_path(model_dir, tower)] {
            if let Some(name) = live.file_name()
                && live.exists()
            {
                // A copy an earlier, interrupted swap retired is older than this one.
                let aside = retired.join(name);
                remove_dir_if_present(&aside)?;
                rename(&live, &aside)?;
            }
        }
        rename(&package_path(staging, tower), &package_path(model_dir, tower))?;
        rename(
            &identity::marker_path(staging, tower),
            &identity::marker_path(model_dir, tower),
        )?;
        *changed += 1;
    }
    Ok(())
}

/// Move back from `retired/` every tower missing from `model_dir`; the caller holds
/// [`identity::swap_lock`]. The restored tower has no marker, so its identity is read from
/// its weights.
fn restore_locked(
    model_dir: &Path,
    staging: &Path,
    towers: &[&'static ClipTowerSpec],
    changed: &mut usize,
) -> std::io::Result<()> {
    let retired = staging.join("retired");
    for tower in towers {
        if identity::is_present(model_dir, tower) {
            continue;
        }
        let mut restored = false;
        for live in [compiled_path(model_dir, tower), package_path(model_dir, tower)] {
            if let Some(name) = live.file_name()
                && retired.join(name).is_dir()
            {
                if !restored {
                    std::fs::create_dir_all(model_dir)?;
                    remove_if_present(&identity::marker_path(model_dir, tower))?;
                }
                rename(&retired.join(name), &live)?;
                restored = true;
            }
        }
        if restored {
            *changed += 1;
        }
    }
    Ok(())
}

/// Flush a directory's entries (the renames in it) to disk. Best-effort: a failure costs
/// only the durability of a swap that [`recover_for`] can still finish.
fn sync_dir(dir: &Path) {
    if let Ok(handle) = std::fs::File::open(dir) {
        let _ = handle.sync_all();
    }
}

/// `std::fs::rename`, with a test-only injected failure for one destination.
fn rename(from: &Path, to: &Path) -> std::io::Result<()> {
    #[cfg(test)]
    if FAIL_RENAME_TO.with(|p| p.borrow().as_deref() == Some(to)) {
        return Err(std::io::Error::other("injected rename failure"));
    }
    std::fs::rename(from, to)
}

#[cfg(test)]
thread_local! {
    static FAIL_RENAME_TO: std::cell::RefCell<Option<PathBuf>> = const { std::cell::RefCell::new(None) };
}

/// Make the next renames onto `to` fail (tests only), `None` to stop.
#[cfg(test)]
pub(crate) fn fail_rename_to(to: Option<PathBuf>) {
    FAIL_RENAME_TO.with(|p| *p.borrow_mut() = to);
}

/// Delete any staged download (partial archives, staged towers, `retired/`), leaving the
/// live model as it is. For when semantic search is off ([`recover`]) and when an upgrade's
/// model was deleted meanwhile, so an unfinished download doesn't sit on disk; the next
/// upgrade starts over. Takes [`identity::swap_lock`], so it never cuts into a swap. Idempotent.
pub(crate) fn discard_staging(data_dir: &Path) -> std::io::Result<()> {
    let _swap = identity::swap_lock();
    remove_dir_if_present(&staging_dir(data_dir))
}

/// Delete every on-disk CLIP model artifact under `data_dir` (staged ones too), so
/// [`state`] reads as not installed and the standard download flow refetches. Idempotent:
/// nothing installed is `Ok(())`. Does NOT touch the stored embeddings; pruning those is
/// the scheduler's `delete_clip_model`. Takes [`identity::swap_lock`] and moves the
/// generation, so a loaded tower doesn't outlive its files.
pub fn remove(data_dir: &Path) -> std::io::Result<()> {
    let _swap = identity::swap_lock();
    identity::bump_generation();
    remove_dir_if_present(&staging_dir(data_dir))?;
    remove_dir_if_present(&clip_model_dir(data_dir))
}

/// Where a download unpacks and verifies before [`recover_for`] swaps it in.
fn staging_dir(data_dir: &Path) -> PathBuf {
    data_dir.join("clip-model.staging")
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
    /// The archive verified, but the weights inside aren't the pinned ones (the pin table
    /// disagrees with itself). Refused, so a swap never installs a model that would read
    /// as outdated forever.
    #[error("CLIP model weights mismatch (expected {expected}, got {actual})")]
    WeightsMismatch {
        /// The pinned weights hash from [`CLIP_TOWERS`].
        expected: String,
        /// What the unpacked weights actually hash to.
        actual: String,
    },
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

/// Install one downloaded tower into `dest_dir` (the staging dir): verify the archive
/// checksum FIRST, and only then unpack it, then check its weights are the pinned ones and
/// record that identity in the tower's marker. The verify-before-unpack order is the
/// data-safety guarantee: a truncated download's bytes never reach the extractor, so a
/// half-model can't be assembled and loaded.
pub(crate) fn install_tower(zip_path: &Path, tower: &ClipTowerSpec, dest_dir: &Path) -> Result<(), InstallError> {
    verify_checksum(zip_path, tower.sha256)?;
    std::fs::create_dir_all(dest_dir)?;
    // A half-finished earlier attempt for this tower goes first, marker before files.
    remove_if_present(&identity::marker_path(dest_dir, tower))?;
    remove_dir_if_present(&compiled_path(dest_dir, tower))?;
    remove_dir_if_present(&package_path(dest_dir, tower))?;
    unzip_into(zip_path, dest_dir)?;
    let weights = package_path(dest_dir, tower)
        .join("Data")
        .join("com.apple.CoreML")
        .join("weights")
        .join("weight.bin");
    let actual = sha256_file(&weights)?;
    if actual != tower.weights_sha256 {
        remove_dir_if_present(&package_path(dest_dir, tower))?;
        return Err(InstallError::WeightsMismatch {
            expected: tower.weights_sha256.to_string(),
            actual,
        });
    }
    identity::write_marker(dest_dir, tower, &actual)?;
    Ok(())
}

fn remove_if_present(path: &Path) -> std::io::Result<()> {
    match std::fs::remove_file(path) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
        other => other,
    }
}

fn remove_dir_if_present(path: &Path) -> std::io::Result<()> {
    match cmdr_fs::dir_read::remove_dir_all(path) {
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

/// A tower's compiled `.mlmodelc` directory (sibling of the `.mlpackage`). This is what the
/// worker actually loads; it's kept after the `.mlpackage` source is reclaimed (plan M5a).
pub(crate) fn compiled_path(model_dir: &Path, tower: &ClipTowerSpec) -> PathBuf {
    model_dir.join(tower.package_dir).with_extension("mlmodelc")
}

/// Whether both towers are present on disk, as the downloaded `.mlpackage` source OR the
/// compiled `.mlmodelc` (plan M5a), whichever model they hold: an install older than the
/// pin keeps serving search and enrichment, stamped with its own identity
/// (`identity.rs`), until a background upgrade swaps the pinned one in. Cheap existence
/// check, safe on any thread.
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
    CLIP_TOWERS.iter().all(|t| identity::is_present(&dir, t))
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

/// The OS version component of the stamp. On macOS the real `major.minor.patch` (an OS
/// upgrade recompiles `.mlmodelc` and can drift ANE output, so it must re-embed); a fixed
/// token elsewhere (CLIP only runs on macOS anyway).
pub(crate) fn os_version() -> String {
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
#[path = "install_test.rs"]
mod tests;
