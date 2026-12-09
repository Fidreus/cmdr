# App path close: the bridge's last sites

Milestone 11 of `docs/specs/app-path-plan.md` (§ 11) as work for many agents, in the shape of
`docs/specs/app-path-gate.md`: Opus decides every site, an applier applies the decisions literally. Issues:
[#1225](https://github.com/getcmdr/cmdr/issues/1225), [#1236](https://github.com/getcmdr/cmdr/issues/1236).

- **Done** (phase 1): `cmdr_fs::volume::conformance` takes `&AppPath` (its `_at` twins folded in), every backend's
  conformance cells name their files typed, and S3's `dotted` cells and ADB's climb cell pin that a typed path refuses
  `..` before any request.
- **Left**: every other bridge crossing, then the deletion of `legacy_unchecked`, `as_std_legacy`, `BridgedPath`, and
  `ListedFolder`, the permanent ban, `app-path-native-crossing`, the `#1225` ignores, and the docs.

## The rule that overrides everything

A site that fits no decided form, or doesn't compile under it, is bounced to the lead, ❌ never improvised. The loud
rules of `app-path-plan.md` hold: byte-identical macOS and Linux, never lossy, wire unchanged, no store migrations. ❌
Never edit a pinned expectation to green a conversion.

## The inventory

`app-path-close/sites.tsv`, made by `perl docs/specs/app-path-close/inventory.pl` (2026-12-09, phase 1 applied): one row
per crossing (crate, file, line, lib or test, kind, a lexical first guess, the source line). 925 rows: 43 are the
bridge's and the wrappers' own definitions, the other 882 are sites. The guess is lexical and NOT a decision
(`on_volume` in `cmdr-listing`, `cmdr-viewer`, and `in_flight_sweep.rs` is another function of the same name).

- **Test sites** (511): `T1` an absolute literal (2), `T2` a relative literal a volume reads under its root (82), `T3` a
  `std::path` value in (279), `T4` an app path out to `std::path` (120), `T5` through a wrapper (28).
- **Production sites** (371): `P1` a `std::path` value in (71), `P2` an app path out (80), `P3` through an engine
  wrapper (`std_of`, `into_std`, `on_volume`, `seam_path`, `engine_path`, `std_seam_path`; 154), `P4` a `BridgedPath`
  field (13), `P5` a `ListedFolder` join (53).
- By crate (sites): `cmdr-operations` 504 (232 lib, 272 test), the app 201 (52, 149), `cmdr-fs` 77 (37, 40), `cmdr-smb`
  34, `cmdr-local` 24, `cmdr-restic` 15, `cmdr-mtp` 7, `cmdr-archive` 5, `cmdr-adb` 4, `cmdr-viewer` 3,
  `cmdr-media-meta` 3, and one each in `cmdr-git`, `cmdr-listing`, `cmdr-multi-rename`, `cmdr-nfs`, `cmdr-webdav`.

## The forms (to decide per wave)

- **Native in** (`P1`, `T3` where the value came from the OS: a tempdir, a mount point, `local_path()`): `from_native`
  with a typed refusal, or `cmdr_fs::testing::app_path_of_native` in a test.
- **Native out** (`P2`, `T4` where the path goes to the OS): `to_native` with a typed refusal; in a test, the typed
  value compared directly when the `std::path` was only there to compare.
- **Typed end to end** (`P3`, and `P1`/`P2` pairs that round-trip an engine's own value): the engine's values become
  `AppPathBuf`, each as its own decided commit before its sites convert. The big ones: the volume transfer engine
  (`transfer/volume/listed_name.rs`'s `std_of` / `into_std` / `on_volume`, 112 calls), `wire_paths::engine_path` /
  `seam_path` (42), the archive edit routes, the delete walker, rollback's `std_seam_path`.
- **Typed joins** (`P5`): `ListedFolder::join` → `PathArithmetic::join` once every folder it takes is canonical.
- **`BridgedPath` fields** (`P4`): an `AppPathBuf` field, plus the native `PathBuf` where the body truly opens the OS.
- **Relative and `..` text** (`T2`, and any `P1` fed one): the volume-rooted typed path (`at(&volume, "x")`); a cell
  pinning what a volume does with relative or climbing text becomes a pin of the typed refusal, as phase 1 did.

## Waves

Bottom-up, so each wave compiles against typed callees:

1. **`cmdr-fs`**: `BridgedPath`, `ListedFolder`'s callers here, `patching`, `scan_walk`, `in_memory`, `remote_paths`,
   `root_echo`, `mkdir_all`, `server_side`, `twin_path`, plus its tests.
2. **The backends and leaves**: `cmdr-local`, `cmdr-smb`, `cmdr-mtp`, `cmdr-adb`, `cmdr-archive`, `cmdr-git`,
   `cmdr-restic`, `cmdr-viewer`, `cmdr-media-meta`, `cmdr-listing`, `cmdr-multi-rename`, `cmdr-nfs` and `cmdr-webdav`'s
   `scratch_dir` (with the app suites that hold its `std::path` form).
3. **`cmdr-operations`**, in sub-waves, each led by its typing commit: (a) `wire_paths` and the starts, (b) the volume
   transfer engine, (c) the archive edit, (d) the delete walker and rollback, (e) its tests.
4. **The app**: production sites, then `operations_host/backend_suites/` (its harness `run_copy` and friends take
   `std::path`, 154 test sites).
5. **Close**: delete the bridge, the permanent ban, `app-path-native-crossing`, the ignores, the docs, the spec wipe.
