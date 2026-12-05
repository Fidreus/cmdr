//! Generated write-engine sequences: the input decodes to a short program (a
//! volume pair, each side playing a real backend, an optional zip, and up to
//! eight copy, move, delete, zip, and touch steps, each with an interrupt at an
//! exact volume call), which runs through the engine's managed starts on one
//! paused runtime, every step judged by the step oracle
//! (`cmdr_operations::fuzzing`, `crates/cmdr-operations/src/fuzzing/DETAILS.md`).
#![no_main]

// A fuzz build of this target that lost `--cfg tokio_unstable` would run with an
// unseeded `select!` and report nondeterminism as findings. The guard lives in
// this bin, not in `cmdr-operations`: cargo-fuzz sets `cfg(fuzzing)` for every
// target, and every target links that crate with its `fuzzing` feature, so a
// guard there refuses to build all the others too.
#[cfg(all(fuzzing, not(tokio_unstable)))]
compile_error!("the write_sequences fuzz build needs RUSTFLAGS='--cfg tokio_unstable' (fuzz/DETAILS.md)");

libfuzzer_sys::fuzz_target!(|data: &[u8]| cmdr_operations::fuzzing::write_sequences(data));
