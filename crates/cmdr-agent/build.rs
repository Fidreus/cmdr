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
    // Cargo runs a build script in its crate's folder, and the linker somewhere else. Not through the
    // manifest-dir variable: `module-cycles` takes that for a script that may read outside its crate,
    // and would then measure this crate again after every edit in the app.
    let path = std::path::absolute(TEST_MANIFEST).expect("the current folder can be read");
    println!("cargo::rustc-link-arg=/MANIFEST:EMBED");
    println!("cargo::rustc-link-arg=/MANIFESTINPUT:{}", path.display());
}
