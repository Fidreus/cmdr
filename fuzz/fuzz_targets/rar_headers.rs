//! The RAR 5 header and RAR 4 block parsers and the header walk against
//! archive-chosen bytes: every header the input holds, then the whole walk with
//! its read-ahead.
#![no_main]

libfuzzer_sys::fuzz_target!(|data: &[u8]| cmdr_archive::fuzzing::rar_headers(data));
