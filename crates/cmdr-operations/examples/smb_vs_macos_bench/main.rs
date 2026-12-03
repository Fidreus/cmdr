//! Cmdr's SMB client against macOS's, on the same share. The harness and how to run
//! it: `bench.rs`. It times macOS's own `smbfs` mount, so it builds and runs on macOS only;
//! elsewhere it says so and exits.

#[cfg(target_os = "macos")]
mod bench;

#[cfg(target_os = "macos")]
fn main() {
    bench::main();
}

#[cfg(not(target_os = "macos"))]
#[allow(clippy::print_stderr, reason = "a dev harness telling its runner why it did nothing")]
fn main() {
    eprintln!("smb_vs_macos_bench measures macOS's own SMB client, so it runs on macOS only.");
}
