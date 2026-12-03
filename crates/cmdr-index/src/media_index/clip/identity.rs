//! Which model a tower on disk actually IS, and the stamp an embedding from it carries.
//!
//! A tower's identity is the SHA-256 of its `weight.bin`. That file is the same bytes in
//! the downloaded `.mlpackage` and in the on-device compiled `.mlmodelc` (Core ML copies
//! it verbatim, verified on macOS 27.2.1 against both pinned towers, 2026-12-03), so one
//! pinned hash recognizes the model before AND after the source reclaim, on any OS.
//!
//! The identity is cached in a `<package_dir>.sha256` marker beside the tower. An install
//! from before markers has none: the first ask hashes the weights once (88 MB image, 254 MB
//! text) and writes the marker with whatever it found, pinned or not. So an older model is
//! recognized as older, keeps working, and stamps its embeddings with its own identity.
//!
//! Every read of a tower's identity and every load of a tower happens under [`swap_lock`],
//! which `install::commit_staged` holds while it swaps a new tower in, so a load never sees
//! half a swap. [`generation`] moves on every swap; the `clip-worker` drops its loaded
//! towers when it does.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Mutex, MutexGuard, PoisonError};

use super::install::{
    CLIP_MODEL_ID, CLIP_TOWERS, ClipTowerSpec, clip_model_dir, compiled_path, os_version, package_path, sha256_file,
};

static SWAP: Mutex<()> = Mutex::new(());
/// How many tower swaps this process has seen. A loaded tower from an older generation is
/// stale, and the `clip-worker` reloads it on its next job.
pub(crate) static GENERATION: AtomicU64 = AtomicU64::new(0);

/// Held while reading a tower's identity together with loading it, and while swapping a
/// tower in, so the two never interleave.
pub(crate) fn swap_lock() -> MutexGuard<'static, ()> {
    SWAP.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Record a swap (or a removal) so loaded towers reload. Call with [`swap_lock`] held.
pub(crate) fn bump_generation() {
    GENERATION.fetch_add(1, Ordering::AcqRel);
}

/// The identity marker beside a tower: the SHA-256 of the `weight.bin` it holds.
pub(crate) fn marker_path(model_dir: &Path, tower: &ClipTowerSpec) -> PathBuf {
    model_dir.join(format!("{}.sha256", tower.package_dir))
}

/// Where a tower's weights sit: in the compiled model when there is one (it's what loads),
/// else in the downloaded source.
fn weights_file(model_dir: &Path, tower: &ClipTowerSpec) -> Option<PathBuf> {
    let compiled = compiled_path(model_dir, tower);
    if compiled.is_dir() {
        return Some(compiled.join("weights").join("weight.bin"));
    }
    let package = package_path(model_dir, tower);
    package.is_dir().then(|| {
        package
            .join("Data")
            .join("com.apple.CoreML")
            .join("weights")
            .join("weight.bin")
    })
}

/// Whether a tower is on disk at all, as its source or its compiled model. Cheap (two
/// `is_dir` calls), so a status read on any thread can ask it.
pub(crate) fn is_present(model_dir: &Path, tower: &ClipTowerSpec) -> bool {
    package_path(model_dir, tower).is_dir() || compiled_path(model_dir, tower).is_dir()
}

/// The identity of the tower on disk (its weights' SHA-256), `None` when it isn't there or
/// its weights can't be read. Reads the marker; without one, hashes the weights once and
/// writes it. Takes [`swap_lock`]; blocking, so call it off latency-sensitive threads.
pub(crate) fn tower_identity(model_dir: &Path, tower: &ClipTowerSpec) -> Option<String> {
    let _swap = swap_lock();
    tower_identity_locked(model_dir, tower)
}

/// [`tower_identity`] for a caller already holding [`swap_lock`].
pub(crate) fn tower_identity_locked(model_dir: &Path, tower: &ClipTowerSpec) -> Option<String> {
    if !is_present(model_dir, tower) {
        return None;
    }
    if let Ok(marker) = std::fs::read_to_string(marker_path(model_dir, tower)) {
        let marker = marker.trim();
        if !marker.is_empty() {
            return Some(marker.to_string());
        }
    }
    let hash = sha256_file(&weights_file(model_dir, tower)?).ok()?;
    if let Err(e) = write_marker(model_dir, tower, &hash) {
        log::warn!(target: "media_index", "couldn't cache the CLIP tower identity for '{}': {e}", tower.artifact);
    }
    Some(hash)
}

/// Write `identity` as `tower`'s marker, staged and renamed so a reader never sees half.
pub(crate) fn write_marker(model_dir: &Path, tower: &ClipTowerSpec, identity: &str) -> std::io::Result<()> {
    let marker = marker_path(model_dir, tower);
    let staged = marker.with_extension("sha256.partial");
    std::fs::write(&staged, identity)?;
    std::fs::rename(&staged, &marker)
}

/// Whether `tower` on disk is the pinned model, so nothing needs fetching for it.
pub(crate) fn is_pinned(model_dir: &Path, tower: &ClipTowerSpec) -> bool {
    tower_identity(model_dir, tower).as_deref() == Some(tower.weights_sha256)
}

/// The CLIP provenance stamp (`media_status.clip_stamp`) for embeddings the image tower
/// with `image_identity` produces on this OS. A model change, a different image tower,
/// or an OS upgrade (which recompiles `.mlmodelc` and can drift ANE output) re-embeds.
pub(crate) fn stamp_for_image_identity(image_identity: &str) -> String {
    stamp_for(image_identity, &os_version())
}

/// [`stamp_for_image_identity`] with the OS component given (for tests).
///
/// The pinned image tower stamps `model=` the pinned model id; any other (an install older
/// than the pin) stamps `model=unpinned`, never the pinned id. The `img=` component is what
/// keeps stamps truthful: rows stamped before it existed may come from an older image tower
/// a presence-only install check took for the pinned one, so each re-embeds once.
pub(crate) fn stamp_for(image_identity: &str, os: &str) -> String {
    let model = if image_identity == CLIP_TOWERS[0].weights_sha256 {
        CLIP_MODEL_ID
    } else {
        "unpinned"
    };
    let short = image_identity.get(..12).unwrap_or(image_identity);
    format!("clip;model={model};img={short};os={os}")
}

/// The stamp for the image tower installed under `data_dir` right now, `None` when the
/// model isn't installed. Hashes an unmarked image tower once; blocking.
pub(crate) fn installed_stamp(data_dir: &Path) -> Option<String> {
    let model_dir = clip_model_dir(data_dir);
    if !CLIP_TOWERS.iter().all(|t| is_present(&model_dir, t)) {
        return None;
    }
    tower_identity(&model_dir, &CLIP_TOWERS[0]).map(|id| stamp_for_image_identity(&id))
}

/// Record `tower` as the pinned model, for tests that fake an install without real weights.
#[cfg(test)]
pub(crate) fn mark_current_for_test(model_dir: &Path, tower: &ClipTowerSpec) {
    std::fs::create_dir_all(model_dir).expect("create the model dir");
    write_marker(model_dir, tower, tower.weights_sha256).expect("write the marker");
}

#[cfg(test)]
#[path = "identity_test.rs"]
mod tests;
