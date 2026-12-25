//! The WebDAV `WWW-Authenticate` parser, and the Digest answer signed from what
//! it read, against server-chosen bytes.
#![no_main]

libfuzzer_sys::fuzz_target!(|data: &[u8]| cmdr_webdav::fuzzing::challenge(data));
