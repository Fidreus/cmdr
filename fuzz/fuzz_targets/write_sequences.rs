//! Generated write-engine sequences: the input decodes to a short program (a
//! volume pair, each side playing a real backend, an optional zip, and up to
//! eight copy, move, delete, zip, and touch steps, each with an interrupt at an
//! exact volume call), which runs through the engine's managed starts on one
//! paused runtime, every step judged by the step oracle
//! (`cmdr_operations::fuzzing`, `crates/cmdr-operations/src/fuzzing/DETAILS.md`).
#![no_main]

libfuzzer_sys::fuzz_target!(|data: &[u8]| cmdr_operations::fuzzing::write_sequences(data));
