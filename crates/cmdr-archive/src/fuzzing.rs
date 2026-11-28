//! Entry points for the fuzz targets in `fuzz/` (repo root), thin wrappers over
//! the reading core's crate-private parsers. Compiled only with the `fuzzing`
//! feature, which no shipped build turns on.

/// The RAR 5 header parser and header walk over `data`, which may start with
/// the signature or straight at a header.
pub fn rar_headers(data: &[u8]) {
    crate::read::fuzz_rar_headers(data);
}
