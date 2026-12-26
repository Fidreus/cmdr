//! Gives this crate's test programs a manifest on Windows, so they can start.
//!
//! The crate links `tauri`, which imports functions that only Common Controls v6 has, and
//! Windows hands that version only to a program whose manifest asks for it. Without one, the
//! test program ends before `main` with `STATUS_ENTRYPOINT_NOT_FOUND` (0xc0000139), so nextest
//! can't even list its tests. The app's `build.rs` does the same for the app's.
//!
//! `rustc-link-arg` reaches only what this package links itself: its tests, never the app.

fn main() {
    const TEST_MANIFEST: &str = "windows/test.manifest";

    println!("cargo::rerun-if-changed=build.rs");
    let target = |key: &str| std::env::var(key).unwrap_or_default();
    if target("CARGO_CFG_TARGET_OS") != "windows" || target("CARGO_CFG_TARGET_ENV") != "msvc" {
        return;
    }
    println!("cargo::rerun-if-changed={TEST_MANIFEST}");
    let dir = std::env::var("CARGO_MANIFEST_DIR").expect("cargo sets CARGO_MANIFEST_DIR for build scripts");
    let path = std::path::Path::new(&dir).join(TEST_MANIFEST);
    println!("cargo::rustc-link-arg=/MANIFEST:EMBED");
    println!("cargo::rustc-link-arg=/MANIFESTINPUT:{}", path.display());
}
