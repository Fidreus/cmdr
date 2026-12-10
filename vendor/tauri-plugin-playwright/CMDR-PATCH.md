# tauri-plugin-playwright 0.4.1, patched

The crates.io release of `tauri-plugin-playwright` 0.4.1 (checksum `8c7577aa…ac43a`, as `Cargo.lock` pinned it), swapped
in through the root `Cargo.toml`'s `[patch.crates-io]`. Everything here is the published package byte for byte, apart
from the change below and the one file left out:

- `Cargo.lock`: a path dependency resolves through the workspace lockfile, so it was never read, and `osv` would scan
  its stale pins as if they shipped.

It's the E2E-only Playwright bridge, behind the app's `playwright-e2e` feature; no release build links it.

## The change

Only the version requirements in `Cargo.toml`, each marked `CMDR-PATCH`; no source file is touched.

- `tauri` `2` → `2.13`, the Linux `webkit2gtk` `2` → `3`, `gtk` `0.18` → `0.19`, and `glib`, `gio`, `cairo-rs` `0.18` →
  `0.22` (what `webkit2gtk` 3 builds on).
- **Why**: Tauri 2.13 moved its Linux stack to `gtk` 0.19 and `webkit2gtk` 3. Both `gtk` lines link the native `gtk-3`
  library, and cargo allows one `links` owner per graph, so 0.4.1's `gtk ^0.18` made the workspace unresolvable with
  Tauri 2.13 even though the plugin is optional (the lockfile resolves every optional dependency).
- **Why `tauri` 2.13 too**: `with_webview` hands the plugin Tauri's own `webkit2gtk::WebView`, so the Linux snapshot
  code compiles only when both sides use the same `webkit2gtk` major.

The same change is upstream PR srsholmes/tauri-playwright#17 (opened 2026-12-02; its author ran `cargo check`,
`clippy`, and `test` for the plugin on Linux and macOS). The Linux snapshot code needed no changes there either.

## Dropping it

When a release past 0.4.1 carries the bump, delete this folder, its `[patch.crates-io]` line, and its `exclude` entry,
and raise the app's `tauri-plugin-playwright` requirement to that release. `desktop-rust-vendor-patch-applied` fails as
soon as a bump past 0.4.1 makes cargo resolve crates.io again.

## Packaging: capped lints

`Cargo.toml` also ends with `[lints.rust] warnings = "allow"`, which every vendored crate carries and every re-vendor keeps (`docs/guides/update-dependencies.md`, the vendored-crate step). It changes no code.
