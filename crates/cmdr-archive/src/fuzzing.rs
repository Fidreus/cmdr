//! Entry points for the fuzz targets in `fuzz/` (repo root), thin wrappers over
//! the reading core's crate-private parsers. Compiled only with the `fuzzing`
//! feature, which no shipped build turns on.

/// The RAR 5 header and RAR 4 block parsers and the header walk over `data`,
/// which may start with either signature (RAR 4 blocks follow its signature) or
/// straight at a RAR 5 header.
pub fn rar_headers(data: &[u8]) {
    crate::read::fuzz_rar_headers(data);
}
