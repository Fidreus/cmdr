//! The pinned CLIP model: its id, the two towers' artifact pins (download hash, size, and
//! weights hash), where each tower sits in the model dir, and the SHA-256 hashing every pin
//! is checked with.
//!
//! The shared vocabulary under both `install.rs` (which downloads, verifies, and swaps
//! towers) and `identity.rs` (which recognizes the tower on disk), so the dependency runs
//! one way: `install` → `identity` → `pins`. This module names neither.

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
    /// The lowercase hex SHA-256 of the tower's `weight.bin`: the installed-content
    /// identity (`identity.rs`), the same bytes in the source and the compiled model.
    pub(crate) weights_sha256: &'static str,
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
pub(crate) fn sha256_file(path: &Path) -> std::io::Result<String> {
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

/// A tower's downloaded `.mlpackage` source directory inside the model dir.
pub(crate) fn package_path(model_dir: &Path, tower: &ClipTowerSpec) -> PathBuf {
    model_dir.join(tower.package_dir)
}

/// A tower's compiled `.mlmodelc` directory (sibling of the `.mlpackage`). This is what the
/// worker actually loads; it's kept after the `.mlpackage` source is reclaimed (plan M5a).
pub(crate) fn compiled_path(model_dir: &Path, tower: &ClipTowerSpec) -> PathBuf {
    model_dir.join(tower.package_dir).with_extension("mlmodelc")
}
