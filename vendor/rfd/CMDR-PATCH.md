# rfd 0.18.0, patched

The crates.io release of `rfd` 0.18.0 (checksum `c4b9d485…bed93`, as `Cargo.lock` pinned it; upstream
`PolyMeilex/rfd` at `2d35d7d0`), swapped in through the root `Cargo.toml`'s `[patch.crates-io]`. It reaches the app
through `tauri-plugin-dialog` 2.9.0. Everything here is the published package byte for byte, apart from the change
below and the one file left out:

- `Cargo.lock`: a path dependency resolves through the workspace lockfile, so it was never read, and `osv` would scan
  its stale pins as if they shipped.

## The change

Only `src/backend/macos/file_dialog/panel_ffi.rs`, marked `CMDR-PATCH`: the Save panel's filters go through a new
`set_allowed_types`. On macOS 11+ (`objc2::available!`, a constant `true` for an arm64 build), it sets
`allowedContentTypes` exactly as 0.18.0 did. On 10.15 it sets the extensions through the older `allowedFileTypes`, which is what every Open
panel in 0.18.0 already uses. The format picker's options keep their `Filter` and go through the same function.

## Why

0.18.0 links `UniformTypeIdentifiers.framework` (macOS 11+) for the Save panel's `UTType` filters, so Cmdr loaded it
hard and dyld refused to start the app on Catalina. `apps/desktop/src-tauri/build.rs` weak-links the framework
(`weak_link_uniform_type_identifiers`), which gets the app open; this patch is the other half, since with the framework
absent `UTType`'s class lookup panics (`class UTType could not be found`). Verified on the Catalina test Mac (10.15.8,
2026-12-04) with a probe binary showing a two-filter Save panel, weak-linked the same way: crates.io 0.18.0 panicked,
this copy showed the panel. Open panels with filters worked on both.

The same change is upstream on the `vdavid/rfd` fork (`macos-10.15-save-filters`), to be proposed to `PolyMeilex/rfd`.

## Dropping it

When an rfd release carries the fallback (and `tauri-plugin-dialog` reaches it), delete this folder, its
`[patch.crates-io]` line, and its `exclude` entry. Keep the weak link in `build.rs` for as long as Catalina is the
floor. `desktop-rust-vendor-patch-applied` fails as soon as a bump past 0.18.0 makes cargo resolve crates.io again.
