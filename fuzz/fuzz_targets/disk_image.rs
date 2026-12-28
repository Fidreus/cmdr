//! A disk image (`.dmg`), or a bare volume with no image around it: its container, its
//! partition map, the HFS+ and APFS trees, the check, and the start of every file. Asserts
//! that no listed item's path can step out of its folder.
//!
//! The libraries behind it may panic on hostile bytes, and the reader contains that
//! (`disk_image/bytes.rs`), so a contained panic isn't a finding. One that gets out is:
//! `libfuzzer-sys` aborts on it. So are an abort, a runaway allocation, and a hang.
#![no_main]

use std::sync::Once;

libfuzzer_sys::fuzz_target!(|data: &[u8]| {
    // libFuzzer's hook turns every panic into an abort, a contained one too.
    static NO_ABORT_ON_CONTAINED: Once = Once::new();
    NO_ABORT_ON_CONTAINED.call_once(|| {
        std::panic::set_hook(Box::new(|panic| eprintln!("{panic}")));
    });
    cmdr_archive::fuzzing::disk_image(data);
});
