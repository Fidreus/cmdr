# Read-only RAR support plan

Browse, view (F3), copy out (F5), and search inside `.rar` archives the way zip, tar, and 7z work today: RAR 5 and RAR 4
(plus RAR 2.x where cheap), solid and non-solid, encrypted (password prompt), and multi-volume sets. Issue:
getcmdr/cmdr#726. Orchestration: `docs/guides/multi-agent-refactors.md`.

## Loud rules (read before every milestone)

1. **Read only, forever.** No RAR encoder, no RAR writer, no `ensure_zip_writable` change. `ArchiveFormat::Rar` is
   unwritable because it isn't `Zip`, the same way `Ooxml` is.
2. **❌ Never read, copy, or paraphrase RARLAB UnRAR source** (nor the `unrar` crate, nor 7-Zip's `Rar*` decoder files,
   which carry the UnRAR restriction). Allowed references, with attribution: RARLAB's public technote
   (https://www.rarlab.com/technote.htm), libarchive's `archive_read_support_format_rar{,5}.c` (BSD-2), rar-codec's
   `read.rs` in https://github.com/danalec/rgx (Apache-2.0), and rarchive (MIT, https://github.com/gelenmedya/rarchive,
   which also has a RAR4 AES KDF and BLAKE2sp). Ported code gets an SPDX/attribution header in the file AND a credit in
   `scripts/check/checks/third-party-vendored.json` in the same commit (that list feeds the shipped notices).
3. **The container parser is OURS, sans-IO**: pure functions over byte slices that answer "parsed" or "need N more
   bytes"; a thin driver reads through `ArchiveByteSource`, so local, SMB, MTP, SFTP, and restic parents all work with
   no new code. ❌ No `std::fs`, no `Read + Seek` assumptions inside the parser.
4. **Every entry name goes through `sanitize_entry_name`** (via `build_index`), and the one-pass extractor matches
   entries by their SANITIZED name, exactly like `sevenz.rs`. ❌ No second sanitizer, no raw-name lookups.
5. **Typed errors only.** `Encrypted` / `WrongPassword` / `Unsupported` / `TooLarge` / `Corrupt` / the new
   `MissingVolume` are variants, ❌ never string-matched (`error-string-match` enforces it). An unsupported cipher (RAR
   2.0 encryption, an unknown KDF version) is `Unsupported`, ❌ never `Encrypted`: never prompt for a password we can't
   use.
6. **Bounded memory, off the executor.** Decoding runs on the passed `Runtime`'s blocking pool, chunks ≤ `CHUNK_SIZE`
   through the bounded channel. Every allocation a header can size (dictionary window, buffered compressed input, header
   size, volume count, KDF iterations) has a cap and fails `TooLarge` before allocating.
7. **Verify integrity on every extract**: CRC32 (and BLAKE2sp where that's all the header has). A mismatch is `Corrupt`,
   or `WrongPassword` when the entry is encrypted and a password was supplied. A decoder that silently produces wrong
   bytes is the worst outcome here (principle 1).
8. **compcol stays behind one seam** (`rar/decode.rs`). It's young (14 stars, first release 2026-09, breaking changes in
   minors), so no compcol type leaks past that file, and its errors map there.
9. **Foreground commands only** in every agent. Strip milestone tags from code, comments, test names, and docs before
   each commit (the guide's `rg` line). Commit per milestone; push with `pnpm land -no-wait`; only the lead lands.
10. **Tests run without RARLAB tools.** Fixtures and golden manifests are checked in; the oracle tools (`lsar`, `unar`,
    `7z`, `bsdtar`, `rar`) only generate and re-verify goldens, in an `#[ignore]` test.

## Decisions made (don't relitigate)

From David (2026-11-28): read only; `compcol` for decompression (`rar3`, `rar5`, `rar2` if cheap; nothing else); our own
container parser; RustCrypto for encryption; header-encrypted RAR5 needs the password to browse; solid archives are
sequential; multi-volume: first volume browsable, other parts dimmed, reads follow siblings through the parent; RAR 7's
large-dictionary algorithm refused by name; dictionary memory cap; fixtures from libarchive / compcol / rar-codec plus
the RARLAB `rar` trial CLI; a fuzz target.

Planner's calls (adapt if the code disagrees, and say so in the report):

- **One `ArchiveFormat::Rar` variant**, label `rar`, `namer()` = `Namer::Bytes` (RAR5 stores UTF-8; RAR4 OEM bytes or
  its Unicode encoding, both decoded to `String` by the parser). RAR4 vs RAR5 is content, not name, so it lives in the
  parsed index, never the enum.
- **`is_sequential()` is `true` for every RAR**, solid or not. The RAR one-pass producer SEEKS past an unwanted
  non-solid entry (no decode), so a non-solid archive costs O(wanted bytes) through it, and a solid one O(group prefix).
  `open_read` of a non-solid entry is direct. So the planner's one-pass route is never worse, and the per-archive solid
  flag never has to reach the name-only `is_sequential`.
- **Continuation volumes are not archives by name**: `format_for_name("x.part2.rar") == None`, so `is_archive` is false,
  Enter treats it as a plain file, and no route mints a volume for it. `x.part1.rar` / `x.part01.rar` / `x.rar` are
  browsable. `.r00`, `.r01`, … never matched `.rar` anyway.
- **A missing later volume fails the listing typed** (`MissingVolume` naming the part), rather than a partial listing:
  RAR5 and RAR4 put the headers of files that start in part N inside part N, so a partial list would silently omit
  files.
- **SFX `.exe` RARs are out**: routing would need a magic scan of every `.exe` (the signature can sit up to ~1 MB in),
  and they're a Windows artifact. Follow-up issue if anyone asks.
- **RAR 1.4 (`RE~^` signature) and RAR 1.5 data are out**: the magic check doesn't match 1.4 (Enter opens it with the
  default app), and a 1.5-method entry (`UNP_VER` 15) is `Unsupported("RAR 1.5")` (compcol's `rar1` isn't license-clean
  for decoding, per its README).
- **Fixture license texts live next to the fixtures** (`crates/cmdr-archive/test-fixtures/rar/LICENSES/`), since
  fixtures never ship; the shipped notices cover compcol automatically through cargo-about and any ported code through
  `third-party-vendored.json`. (Decision 5 below asks David to confirm.)

## Decisions David must make (block the noted milestone)

Settled by the lead on 2026-11-28 with the recommended option, all reversible; David may override: 1 (a) cap at 256 MiB
plus a follow-up issue for the upstream compcol streaming PR (opening it needs David's go), 2 (a) 1 GiB, 3 (a) `.cbz`
writable like `.zip`, 4 (a) plain file, 5 beside the fixtures only.

1. **RAR4-era compressed members are buffered whole in RAM** (blocks M3). compcol's `rar3::Decoder` keeps the ENTIRE
   compressed member in memory before it decodes a byte (`decoder.rs`: "the compressed stream is still buffered in full
   by `decode`", verified by reading compcol 0.8.0 source, 2026-11-28). A 2 GB compressed RAR4 member costs 2 GB RAM.
   Stored (`-m0`) members, RAR5, and RAR2 stream fine.
   - (a) Ship with a cap (`RAR3_MAX_BUFFERED_INPUT`, 256 MiB): bigger compressed RAR4 members refuse as `TooLarge`; in
     parallel, draft an upstream compcol PR making `rar3` input incremental (David's go needed per
     `~/.claude/docs/opening-upstream-prs.md`), and lift the cap when it lands.
   - (b) Vendor compcol into `vendor/compcol/` now and patch `rar3` ourselves (a 2,300-line decoder; the bit reader must
     learn to suspend mid-symbol).
   - Recommendation: (a). It's a clear win for every RAR5 user today and a bounded refusal for rare huge RAR4 members.
2. **RAR5 dictionary cap** (blocks M3). The window is sized
   `min(dictionary, next_pow2(unpacked bytes of the solid group))`, so a 10 MB file in a 1 GB-dictionary archive
   allocates 16 MB. The cap only bites archives that really use a huge dictionary on huge data. (a) 1 GiB (compcol's own
   maximum; every RAR5.0 archive up to `-md1g` opens), (b) 256 MiB (matches `XZ_MEMORY_LIMIT_KIB`; `-md512m`+ archives
   over 256 MB refuse). Recommendation: (a), because WinRAR users do pick 1 GB dictionaries for big backups and the
   sizing rule keeps the common case small.
3. **`.cbz` writable?** (blocks M2). Comic archives: `.cbr` (RAR), `.cb7` (7z), `.cbt` (tar) are read-only by format.
   `.cbz` is a zip: (a) writable like `.zip` (it's a user-assembled image archive; nothing breaks if a page is renamed),
   (b) read-only like `.docx` (new variant or `Ooxml`). Recommendation: (a).
4. **Enter on a dimmed continuation part** (blocks M5): (a) plain file (opens with the default app, like Total
   Commander), (b) jump into the set's first volume. Recommendation: (a) for this effort; (b) is a small follow-up.
5. **Fixture attribution place** (M1): license texts beside the fixtures (planner's call above) vs also listing them in
   `third-party-vendored.json` (whose contract is "material Cmdr ships"). Recommendation: beside the fixtures only.

## Fresh look at the current code (2026-11-28, `47b0e9398c`)

- **Format vocabulary**: `crates/cmdr-fs/src/archive_format.rs` (`ArchiveFormat`, `SUFFIXES`, `label`, `is_sequential`,
  `namer`, the boundary splits). FE mirror: `apps/desktop/src/lib/file-explorer/pane/archive-paths.ts`
  (`SUPPORTED_ARCHIVE_SUFFIXES`, `WRITABLE_ARCHIVE_SUFFIXES`), with a parity test that parses the Rust `SUFFIXES` table.
  `FileEntry.is_archive` (`crates/cmdr-fs/src/entry.rs:273`) reads `has_supported_archive_extension`.
- **Magic**: `crates/cmdr-archive/src/boundary.rs::bytes_match_archive_magic` (exhaustive match, 512-byte prefix),
  shared by the local and remote confirm (`boundary_on_parent.rs`).
- **The 7z path is the model**: `src/read/sevenz.rs` (parse → `Vec<(RawEntry, H)>`, `SevenZStore::open_read` →
  `stream_entry`, `stream_subtree` with sanitized-name matching and early stop, password-aware error mapping),
  `src/read/index.rs` (`EntryStore` is the ONE per-format dispatcher; `ArchiveIndex::parse` matches on format;
  `spawn_subtree_extract` picks the one-pass producer; `zip_header_offset` matches `EntryStore` too), `src/read/raw.rs`
  (`RawEntry`, `MAX_TREE_NODES`), `src/read/extract.rs` (`SubtreeTx`, `SubtreeMember`), `src/read/reader.rs`
  (`ArchiveEntryReader::spawn_with`, `pump_chunks`, `pump_read`, `CHUNK_SIZE`), `src/read/source.rs`
  (`ArchiveByteSource`, `SourceReader`, `TailCachedSource`, `BytesSource`, `LocalFileSource`), `src/read/error.rs`
  (`ArchiveError`, exhaustive `ErrorLogText`), `src/read/format.rs` (`XZ_MEMORY_LIMIT_KIB` is the cap precedent).
- **Volume layer**: `src/volume.rs` (`index()` / `load()` pick local vs remote source by
  `parent.supports_local_fs_access()`; `open_remote_source` wraps `VolumeByteSource` in `TailCachedSource`;
  `to_volume_error` is exhaustive on purpose), `src/volume_streams.rs` (`VolumeByteSource`), `src/read/cache.rs` (key
  `(path, size, mtime)` of ONE file).
- **Passwords**: `crates/cmdr-archive/DETAILS.md` § "Password-protected archives". `password_snapshot()` already flows
  into parse, `open_read`, and `open_sequential_extract`; `Encrypted`/`WrongPassword` →
  `VolumeError::NeedsPassword { container: Archive, wrong_attempt }`; header-encrypted archives surface at browse time
  via `ListingErrorReason::ArchiveNeedsPassword` and the FE `UnlockDialog`. RAR needs no new password plumbing.
- **App-side matches on `ArchiveFormat`** (the compiler finds them all): `cmdr-listing-wasm/src/commands.rs`,
  `cmdr-operations/src/archive_edit/*` (routing, compress targets),
  `apps/desktop/src-tauri/src/tools/read/inspect/ archive.rs` (uses `label()`),
  `file_system/volume/manager/archive_routing.rs:202` (`format_for_name(..).unwrap_or(Zip)` after a confirm; with
  continuation parts returning `None`, the confirm never passes for them, so the fallback stays unreachable; keep it
  that way).
- **Already RAR-aware elsewhere** (nothing to do): `native_drag/uti.rs` (`com.rarlab.rar-archive`), `binary-warning.ts`,
  `compress_estimate.rs` (incompressible), the search keyword map, `cmdr-about/src/sniff.rs`.
- **Fuzzing**: `fuzz/` is its own workspace with its own `Cargo.lock` and `[patch.crates-io]`;
  `fuzz_targets/ archive_index.rs` parses each format from bytes; `archive_entry_name.rs` covers the sanitizer.
- **Dimming precedent**: hidden rows dim through `rowIsHiddenDimmed` in `views/FullList.svelte` /
  `views/BriefList.svelte` and `FileIcon`'s `dimmed` prop (`.icon-wrapper.is-dimmed`, listed in `opacity_check.go`).
- **Error-reason precedent for a new typed archive failure**: `VolumeError::NestedArchive` →
  `ListingErrorReason::NestedArchive { path }` (`crates/cmdr-fs/src/volume/friendly_error/volume_error.rs:237`).
- **Checked-in binary fixtures precedent**: `crates/cmdr-archive/test-fixtures/` + `include_bytes!` consts in
  `src/test_fixtures.rs` (pub under the `testing` feature; the crate's public-surface ceiling in `index-crate-isolation`
  counts those, so keep the new ones `pub(crate)` unless the app's tests need them).
- **Crypto in `Cargo.lock`** (newer lines to pick, so nothing duplicates further): `aes 0.9.3`, `cbc 0.2.1`,
  `sha2 0.11.1`, `hmac 0.13.0`, `pbkdf2 0.13.0`, `sha1 0.11.0`, `blake2 0.11.0`, `crc32fast 1.5.0`.

### compcol 0.8.0 fit (desk-checked from the crates.io source, 2026-11-28)

- **Version and health**: 0.8.0 published 2026-11-10 (≥ 3 days), MIT, zero non-optional deps, `no_std` +
  `#![forbid(unsafe_code)]`, MSRV 1.95 (we pin 1.100), so `cargo deny` should pass (MIT is allowlisted; confirm by
  running it in M3). Builds for `wasm32` (the browser demo links `cmdr-archive`). 14 GitHub stars, very active, fuzzed
  per decoder, differential-tested against UnRAR 7.23 per its README. Features to enable:
  `default-features = false, features = ["alloc", "rar2", "rar3", "rar5"]` (`rar3` pulls `ppmd`).
- **API**: `compcol::Decoder::decode(&mut self, input, output) -> (Progress, Status)` and `finish(output)` over
  caller-owned buffers, `set_output_limit`, `reset`. State persists across calls. Fits our pump loop.
- **rar5**: needs the container's unpacked size (`with_unpack_size_and_window`) and window (`128 KiB << N` from the
  compression info). ❗ It CLAMPS the window to 1 GiB silently, so we refuse larger dictionaries before constructing.
  Solid groups: feed members' packed runs as one stream and call `add_file_boundary(offset)` per member (needed for x86
  filters). It accepts all input into an internal queue, so the driver must feed small chunks and only when the decoder
  reports no progress. Filters: Delta, x86 E8, E8E9; **ARM (type 3) is `Unsupported`** (libarchive's `rar5_arm` fixture
  exercises it). Block size ≤ 16 MiB, so its per-block buffering is bounded. No CRC/BLAKE2 verification (ours).
  Unknown-unpacked-size streams stop at the last-block flag.
- **rar3** (RAR 2.9–4.x, `UNP_VER` 29/36): LZ + PPMd var. H + standard VM filters by fingerprint (custom VM programs →
  `Unsupported`), solid via `with_solid()` + `begin_solid_member(unpack_size)`, output bounded (~4.3 MiB), dictionary
  fixed at 4 MiB (covers every RAR3 dictionary). ❗ **Input buffered whole per member** (Decision 1).
- **rar2** (`UNP_VER` 20/26): incremental input, audio filter, but **no solid mode**: solid RAR2 → `Unsupported`.
- **Per-byte queue cost**: rar5 pushes and pops bytes one at a time through `VecDeque`s. Throughput is unmeasured; M3
  measures it (Risk 3).

## Module shape (target)

`crates/cmdr-archive/src/read/rar/` with its own `CLAUDE.md` + `DETAILS.md` (the sibling pair check requires both):

- `mod.rs`: `RarStore` (the `EntryStore::Rar` arm: per-entry segments, method, version, dictionary, solid-group
  membership, crypto params, checksum, redirection), `parse`, `open_read`, `stream_subtree`.
- `vint.rs`, `v5.rs` (RAR5 headers), `v4.rs` (RAR4 blocks, the Unicode-name decoder, DOS times): pure, sans-IO.
- `walk.rs`: the driver that reads headers through `ArchiveByteSource` (per volume) and skips data by packed size.
- `decode.rs`: the ONLY compcol importer; the method/version → decoder choice, window sizing, caps, error mapping.
- `crypto.rs`: RAR5 KDF + check value + AES-256-CBC + tweaked checksums; RAR4 KDF + AES-128-CBC.
- `checksum.rs`: CRC32 and BLAKE2sp.
- `volumes.rs`: naming schemes, sibling enumeration, the multi-volume segment reader.
- `fuzzing.rs` (behind a `fuzzing` feature, like `crates/cmdr-nfs/src/fuzzing.rs`).

Split further whenever `file-length` asks; ❌ don't bump it for a parser that could be two files.

## Milestones

Sized for one agent with ~400k tokens each. Sequential. Each agent reads this plan, the docs listed under its Scope, and
reports in ≤ 350 words.

### M1: fixtures, goldens, and the oracle harness

**Scope**

- Install RARLAB's macOS `rar` trial CLI (David approved): download the current arm64 macOS tarball from
  https://www.rarlab.com/download.htm into its own scratchpad dir, put `rar` in `~/.local/bin` (no brew, no repo copy),
  and record the version.
- Collect small fixtures into `crates/cmdr-archive/test-fixtures/rar/` (target: each ≤ 64 KiB, total ≤ ~1.5 MiB):
  - libarchive (BSD-2; `libarchive/test/*.rar.uu`, uudecode them): `rar.rar` (RAR4 basic), `rar_unicode`, `rar_windows`,
    `rar_compress_normal`, `rar_compress_best` (PPMd), `rar_multi_lzss_blocks`, `rar_filter`-style VM filter one if
    small enough (else make our own), `rar_encryption_data` / `_header` / `_partially`, `rar_subblock`, `rar_noeof`,
    `rar_invalid1`, `rar_endarc_huge`, `rar_newsub_huge`, `rar_symlink_huge`, `rar_ppmd_use_after_free{,2}`,
    `rar_multivolume.part000[1-4]` (only if under budget), and RAR5: `rar5_stored`, `_compressed`, `_multiple_files`,
    `_multiple_files_solid`, `_solid`, `_unicode`, `_win32`, `_symlink`, `_hardlink`, `_dirdata`, `_blake2`,
    `_fileattr`, `_owner`, `_extra_field_version`, `_different_window_size`, `_different_solid_window_size`,
    `_solid_window_grow`/`_shrink`, `_arm`, `_encrypted`, `_encrypted_filenames`, `_solid_encrypted`,
    `_multiarchive_solid.part0[1-4]`, plus the hostile ones (`_bad_tables`, `_distance_overflow`,
    `_extra_field_underflow`, `_redir_overflow`, `_truncated_huff`, `_unpacked_size_exceeds_declared`,
    `_window_buf_and_size_desync`, `_bytes_remaining_underflow`, `_invalid_dict_reference`, `_leftshift1/2`,
    `_owner_name_toolong`, `_group_name_toolong`).
  - rar-codec (Apache-2.0): `testdata/rar/rar5-mv.part0[1-5].rar` + its `.expected` bodies.
  - Made with our `rar` CLI, each with its exact command recorded: RAR5 encrypted content with a known password
    (`test_password_1`), header-encrypted (`-hp`), a ≥ 30-character password (RAR4 KDF landmine), solid (`-s`), solid
    with `-s<N>` groups, RAR4 via `-ma4` (stored, normal, `-m5` PPMd, solid, encrypted `-p`, header-encrypted `-hp`,
    old-style volume names `-vn` producing `.rar/.r00/.r01`), RAR5 multi-volume (`-v20k`) with a file spanning three
    parts, a 0-byte file, an empty folder, a Unix-mode `run.sh` (`0o755`), a high-precision mtime, a file with `-htb`
    (BLAKE2 only), a `-qo+` quick-open archive, a comment (`-z`), a recovery record (`-rr`), an `-mc` ARM filter if
    `rar` can force one, and a RAR 7 `-md8g` large-dictionary header (keep the content tiny; we only need the header to
    refuse). All test data obviously fake (`test_user_1`, `notes.txt`), per `AGENTS.md`.
  - compcol's own RAR fixtures are inner payloads, not archives; don't copy them (they still serve as decoder references
    if M3 needs a minimal repro).
- License texts in `test-fixtures/rar/LICENSES/` (libarchive BSD-2, rgx Apache-2.0 + its NOTICE excerpt), and one
  provenance list (fixture → source URL/commit or the `rar` command) in the new `src/read/rar/DETAILS.md` § Fixtures.
- **Golden manifests**: per fixture, a checked-in `*.expected.json` (path, is_dir, is_symlink + target, size, mtime as
  Unix seconds, mode when recorded, encrypted, SHA-256 of content, or `"error": "<kind>"` for fixtures that must fail).
  Generated by an `#[ignore]` oracle test (`rar_oracle_regenerate`) that runs `lsar -json` + `unar` and cross-checks
  with `7z l -slt` / `bsdtar -tvf` where they support the fixture. Two oracles disagreeing is a flag in the report, not
  a silent pick. The pure tests from M2 on compare against these files.
- `test_fixtures.rs`: `include_bytes!` accessors (or a `rar_fixture(name)` loader), `pub(crate)` unless the app needs
  one.

**Intentions**: every later milestone tests against reality, not against our reading of the technote. The goldens make
"we list and extract exactly what `unar` does" a mechanical check.

**Landmines**

- Some libarchive fixtures are deliberately broken; their golden is an error kind (from what libarchive's test expects),
  not an oracle listing.
- `lsar` reports mtimes in local time for RAR4 DOS times: normalize in the oracle test, and document the zone used.
- The repo is public: no real names, paths, or passwords in fixtures (`rar` records the archiving machine's paths only
  if asked; check with `lsar -L`).
- The trial `rar` CLI is for evaluation; it's only used to create test data.
- Big files (> 64 KiB) need a reason in the report; libarchive's 1.4 MB ones stay out.

**Test plan**: the oracle test runs green locally (`cargo nextest run -p cmdr-archive rar_oracle --run-ignored all`);
`pnpm check --fast`.

**DONE**: fixtures + licenses + goldens committed; the provenance list complete; `rar` version recorded; no Rust
production code touched.

### M2: the format, routing, and listing (RAR5, then RAR4), plus stored reads

**Scope**

- `ArchiveFormat::Rar` in `crates/cmdr-fs/src/archive_format.rs`: suffixes `.rar` and `.cbr`; continuation-part rule
  (`.partN.rar` with N > 1 after stripping leading zeros → `None`; `.part1.rar`, `.part01.rar`, … → `Rar`); `label`
  `rar`; `is_sequential` true; `namer` Bytes. Update the round-trip and sequential tests.
- Adjacent bounded wins (same commit, same tables): `.cb7` → `SevenZ`, `.cbt` → `Tar(Plain)`, `.cbz` → per Decision 3.
  Mirror every suffix and the continuation rule in `archive-paths.ts` (keep the parity test passing; extend it to cover
  the continuation rule), and in `WRITABLE_ARCHIVE_SUFFIXES` only if Decision 3 is (a).
- Magic in `bytes_match_archive_magic`: RAR5 `52 61 72 21 1A 07 01 00`, RAR4 `52 61 72 21 1A 07 00`. Tests in
  `boundary_test.rs` (both, plus RAR 1.4 `RE~^` not matching).
- `src/read/rar/` per the module shape: vint, RAR5 header parse (main, file, service, encryption, end; extra records:
  file encryption, hash, high-precision time, version, redirection, Unix owner, service data), RAR4 block parse (marker,
  main, file, new sub-block, end; the old 0x75–0x79 blocks skipped by size), the header walk through `ArchiveByteSource`
  (single volume for now), `RawEntry` production, `EntryStore::Rar`, `ArchiveIndex::parse` arm.
- Reading STORED (method 0), unencrypted, single-volume entries through `ArchiveEntryReader` with CRC32 verification, so
  F3 and copy-out work end to end for `-m0` archives.
- `ArchiveError` gets nothing new yet; fix its `NotAnArchive` doc/`Display` ("not a zip archive") to be format-neutral.
- The `archive_index` fuzz target gains `ArchiveFormat::Rar`; a new `rar_headers` target fuzzes the pure header parsers
  directly (through `rar/fuzzing.rs`); add `compcol` to `fuzz/Cargo.toml`'s lock later (M3), not now.
- Docs: `src/read/rar/CLAUDE.md` + `DETAILS.md`; update `src/read/CLAUDE.md` module map, `src/read/DETAILS.md` (format
  list, magic list), `crates/cmdr-archive/CLAUDE.md` (formats line), `docs/architecture.md`'s archive line.

**Intentions**: after this milestone a RAR browses everywhere a zip does (local and remote parents, the pane, Ask Cmdr's
`inspect_file`, the browser demo if it lists archives), and every listing matches the M1 goldens. Encrypted and
compressed entries list correctly and refuse to read with a typed `Unsupported` placeholder that M3/M4 replace.

**Landmines**

- **Header CRCs**: RAR5 header CRC32 covers the header from the size field; RAR4's `HEAD_CRC` is the low 16 bits of
  CRC32 over the header from `HEAD_TYPE`. A mismatch is `Corrupt`, except the RAR4 old-format quirks libarchive
  documents; follow the fixtures.
- **Sizes are attacker-controlled**: RAR5 vints are up to 10 bytes; header size is capped (RAR5 spec: 2 MiB);
  `data_size`/`PACK_SIZE` can point past EOF (`Corrupt` at read time, not parse time, unless it breaks the walk);
  `ADD_SIZE`/`HIGH_PACK_SIZE` 64-bit math must be checked (`checked_add`), never wrap. Entry count enforces
  `MAX_TREE_NODES` like 7z does.
- **RAR4 names**: flag 0x200 means `OEM name \0 encoded Unicode`, decoded with RAR's high-byte compression scheme
  (libarchive's `read_header` documents it); without 0x200 the bytes are OEM (CP437-ish for a Windows host, usually
  UTF-8 for a Unix host). Decode best-effort like zip does, ❌ never panic on invalid bytes. RAR4 separators are `\`;
  `sanitize_entry_name` splits both.
- **Directories**: RAR5 file flag 0x1; RAR4 `(flags & 0xE0) == 0xE0` or the directory attribute bit.
- **Times**: RAR5 mtime is Unix u32 (flag 0x2) or the high-precision extra record (Windows FILETIME or Unix ns); RAR4 is
  a DOS date-time = the writer's LOCAL wall clock, so reuse `zip_times`' `wall_clock_to_unix`, plus the extended-time
  block (flag 0x1000) when present. `None` when nothing is recorded.
- **Modes**: host OS Unix (RAR5 host 1, RAR4 host 3) → low nine bits of the attributes; Windows → `None`
  (`ArchiveNode::mode` rules in `src/read/CLAUDE.md`).
- **Symlinks / hardlinks / file copies** (RAR5 redirection record, RAR4 Unix symlink via host 3 + `S_IFLNK`): symlinks
  list as `is_symlink` and extract to nothing (the existing safety); hardlinks and file copies list as files, and
  reading one resolves to its target's data by SANITIZED name (a missing or later target → `Corrupt`). A redirection
  target is never joined onto a path.
- **Service headers** (`CMT`, `QO`, `ACL`, `STM`, `RR`) and RAR4 sub-blocks never become nodes. Quick-open is a possible
  future speedup only; ❌ don't trust it over the real headers.
- **A RAR4 archive with `MHD_PASSWORD` (0x80) or a RAR5 archive encryption header**: parse must fail `Encrypted` (M4
  makes it browse with a password); don't half-list.
- **Encrypted names in the tree**: content-encrypted entries list normally with `encrypted = true`.
- **Continuation volumes in this milestone**: a multi-volume first part lists only what part 1 holds and marks split
  entries; reading a split entry is `Unsupported` until M5. Write that down in the DETAILS so nobody ships it as done.
- **Remote parents**: RAR headers sit at the FRONT, interleaved with data, so `TailCachedSource` doesn't help. A walk
  over many small files is one `read_range` per header unless something reads ahead. Add a read-ahead decorator in
  `source.rs` (forward window, e.g. 1 MiB, used only during the parse, like `TailCachedSource` is) and pin its fetch
  count with a test.
- `ArchiveFormat` is matched exhaustively in several crates; the compiler lists them. `ensure_zip_writable` needs no
  change (and ❌ must not get one).
- The public-surface ceiling: new `pub` items may trip `index-crate-isolation`; prefer `pub(crate)`.

**Test plan**: TDD per header type against the fixtures; listing tests compare every fixture's tree to its golden (paths
after sanitizing, sizes, mtimes, modes, dirs, symlinks); stored-entry reads match the golden SHA-256 and a corrupted
byte fails CRC as `Corrupt`; a hostile-name fixture (hand-patched `..\evil.txt`, equal-length patch like
`test_fixtures`' zip ones) quarantines; boundary magic tests; `format_for_name` tests incl. continuation parts and comic
suffixes; FE parity test; volume-layer tests on a temp file AND through `InMemoryVolume` as a remote parent (browse +
stored read). Fuzz both targets for a few minutes locally (`pnpm check fuzz` per `fuzz/CLAUDE.md`). Gates:
`pnpm check --fast && pnpm check svelte-tests-related`, `pnpm check clippy`, the touched Rust tests,
`pnpm check desktop-rust-listing-wasm` if the wasm build is affected.

**DONE**: every non-hostile fixture lists exactly like its golden; hostile ones fail typed without panics; stored reads
work; docs updated; branch pushed with `pnpm land -no-wait`.

### M3: compressed and solid extraction through compcol

**Scope**

- Add `compcol` (`default-features = false, features = ["alloc", "rar2", "rar3", "rar5"]`) to `cmdr-archive` and to
  `fuzz/Cargo.toml`'s lock; run `cargo deny check`; regenerate the third-party notices
  (`pnpm check third-party-notices`) and commit them.
- `rar/decode.rs`: choose the decoder by version (RAR5 compression-info version 0 → `rar5`; RAR4 `UNP_VER` 29/36 →
  `rar3`; 20/26 → `rar2` non-solid only; 15 → `Unsupported("RAR 1.5")`; RAR5 version 1 (RAR 7's large-dictionary
  algorithm) or a dictionary over 4 GiB → `Unsupported("RAR 7 large dictionary")` by name, ❌ never `Corrupt`).
- The decode pump: feed packed bytes in ≤ 64 KiB chunks from the entry's data segments, drain into `CHUNK_SIZE` outputs,
  `set_output_limit(unpacked size)` (sum for a solid group), CRC32 or BLAKE2sp at the end.
- Window sizing: `min(dictionary, next_pow2(group unpacked total))`, at least compcol's 128 KiB minimum, refused over
  the Decision 2 cap as `TooLarge` (constant `RAR5_WINDOW_LIMIT` beside `XZ_MEMORY_LIMIT_KIB`, its doc carrying why).
  For a solid group use the MAX dictionary across the group's members (libarchive's `different_solid_window_size`,
  `solid_window_grow/shrink` fixtures).
- RAR3 buffered-input cap per Decision 1 (`RAR3_MAX_BUFFERED_INPUT`, `TooLarge` over it, checked against the header's
  packed size BEFORE reading).
- Solid groups: a group is a maximal run of entries where each later member carries the solid flag (RAR5
  compression-info bit 6; RAR4 file flag 0x10; RAR4 main-header solid flag too). `open_read` of a solid member decodes
  from the group's start, discarding earlier members through the same decoder (rar5: one continuous stream +
  `add_file_boundary`; rar3: `begin_solid_member` per member). Non-solid members decode alone.
- `stream_subtree`: walk entries in archive order; seek past unwanted non-solid entries without decoding; decode a solid
  group only through its last wanted member; early stop; consumer-drop cancels (the `SubtreeTx` send-fails path).
- Error mapping from compcol (`Unsupported` → `Unsupported`, e.g. the ARM filter or a custom VM program;
  `OutputLimitExceeded` / `Corrupt` / `UnexpectedEnd` / Huffman/distance errors → `Corrupt`).
- Measure throughput: generate a ~200 MB mixed corpus locally (not committed), compare our extract against `unar` for
  RAR5 normal, RAR5 solid, and RAR4 normal, and record it in `docs/notes/performance/` (linked from the rar DETAILS). If
  rar5 is far slower than `unar` (say under a third of its speed), file it as a follow-up with numbers; don't fix
  compcol in this milestone.
- Extend the `archive_index` fuzz target to read compressed RAR entries (it already reads the first files bounded).

**Intentions**: every unencrypted single-volume fixture extracts byte-identical to its golden, through `open_read`, the
one-pass extractor, and the volume layer (local and remote), with peak memory bounded by the window plus channel.

**Landmines**

- **Feeding discipline**: rar5 swallows all input given; only feed more after a call that made no output progress, or
  the queue grows with the compressed size. Pin it with a `CountingSource` test that a large stored-then-compressed
  member never has more than a few chunks read ahead.
- **rar3 is decode-on-`finish`**: feed the whole (capped) member, then call `finish` repeatedly to drain; `decode` calls
  after the first `finish` drain too.
- **Unknown unpacked size** (RAR5 flag 0x8): no output limit from the header; cap by the window and the tree size
  reports `None`/0. Check how `ArchiveNode.size` and the copy scan treat it.
- **compcol silently clamps windows**: always pass a validated window; a test with a fixture whose dictionary exceeds
  the cap must fail `TooLarge` before any allocation.
- **RAR5 x86 filters in solid groups need file boundaries**, or only the x86 member corrupts (compcol's own test pins
  this); the CRC check catches it, but don't rely on that.
- **Late integrity failure**: CRC mismatches arrive after bytes were streamed; the copy engine already handles a late
  stream error for 7z/ZipCrypto. Verify a mid-copy `Corrupt` leaves no partial destination
  (`crates/cmdr-operations/src/transfer/volume/DETAILS.md`).
- **Per-entry `open_read` in a big solid archive is O(prefix)** by nature; that's why `is_sequential` is true. Don't try
  to cache decoder state across reads in this effort.
- `compcol::Error` might grow variants; match it exhaustively in `decode.rs` so a new one fails to compile.
- Browser demo build: compcol is `no_std`; still run the wasm check once.

**Test plan**: TDD per decoder path against the fixtures: rar5 stored/normal/best/solid/`-s<N>` groups/different
windows, rar4 normal/PPMd/solid/filters, rar2 if a fixture exists, ARM → `Unsupported`, RAR 7 header → `Unsupported`,
over-cap dictionary → `TooLarge`, hostile libarchive fixtures → typed errors with no panic and bounded memory; one-pass
decode-count test (`CountingSource`, as `multiformat_test.rs` does for 7z): a solid subtree decodes its group once, a
non-solid subtree decodes only wanted entries; bounded-chunk test; concurrent independent reads of two non-solid
entries; remote parent via `InMemoryVolume`. Gates as in M2 plus `pnpm check clippy`, `cargo deny check`, the
third-party-notices check, and `desktop-rust-listing-wasm`.

**DONE**: all unencrypted single-volume fixtures extract byte-identical to goldens; perf note committed with numbers;
deps, deny, and notices green; branch pushed.

### M4: encryption (RAR5, then RAR4)

**Scope**

- Add the RustCrypto crates (versions already in `Cargo.lock`, newer lines): `aes`, `cbc`, `sha2`, `hmac`, `pbkdf2`
  (maybe unused, see below), `sha1`.
- RAR5 content encryption: the file encryption extra record (version 0 = AES-256; flags: password check present, tweaked
  checksums; `lg2_count`; 16-byte salt; 16-byte IV; 12-byte check value = 8-byte check + 4-byte checksum).
  PBKDF2-HMAC-SHA256 with `2^lg2_count` iterations gives the key; continuing the SAME chain 16 more iterations gives the
  hash key, 16 more the password check (XOR-folded to 8 bytes). Compare against the stored check → deterministic
  `WrongPassword` at open, before any decode. AES-256-CBC over the packed data (padded to 16), decrypt in the pump
  before the decoder.
- Tweaked checksums (encryption flag 0x2): the stored CRC32/BLAKE2 is HMAC-SHA256-converted with the hash key; verify in
  the converted form, or every encrypted file "fails" its CRC.
- RAR5 header encryption (archive encryption header right after the signature): every later header is
  `16-byte IV + AES-256-CBC(header, padded to 16)`; the parse needs the password (`Encrypted` without, `WrongPassword`
  on a check mismatch), exactly like a header-encrypted 7z, through the existing `password_snapshot()` at parse.
- Caps: `lg2_count` ≤ 24 (refuse higher as `Unsupported` or `TooLarge`, documented; 2^24 is already seconds of CPU).
  Cache the derived keys per `(salt, lg2_count)` within one parse/read so a 10k-entry archive sharing one salt derives
  once (and per archive volume instance, wiped with `Zeroizing`).
- RAR4 AES-128 (if it stays cheap; budget about a quarter of the milestone): KDF = SHA-1 over
  `UTF-16LE(password) + 8-byte salt + 3-byte LE counter`, 0x40000 rounds, IV bytes sampled every 0x4000 rounds, key from
  the final digest with RAR's word byte order (references: rarchive MIT, the technote). File flag 0x04 + salt flag
  0x400; header encryption via main flag 0x80 (each header preceded by a salt). No verifier: a wrong password shows as a
  CRC mismatch at the entry end (late, like ZipCrypto) or a header CRC failure at parse → `WrongPassword` when a
  password was supplied. If it can't go green in budget, RAR4-encrypted entries stay `Unsupported` (never a prompt), and
  a follow-up issue records why.
- RAR 2.0's proprietary cipher (`UNP_VER` ≤ 20 with the encrypted flag) → `Unsupported`.
- E2E: extend the archive-password Playwright spec (`apps/desktop/test/e2e-playwright/mcp-archive-password.spec.ts`)
  with a header-encrypted RAR5 (browse prompt) and a content-encrypted one (copy prompt).

**Intentions**: a password-protected RAR behaves exactly like a password-protected 7z in the UI: the same prompt, the
same wrong-password retry, the same "remember for this archive" lifetime; no UI changes.

**Landmines**

- **The KDF chain**: computing key, hash key, and check as three separate `pbkdf2` calls costs three times the work; run
  the HMAC iteration loop once (it's one SHA-256 block of output) and capture the three values. That's why the `pbkdf2`
  crate may end up unused (then don't add it).
- **RAR4's SHA-1 variant**: RAR 2.9's KDF hashes with a SHA-1 that writes its expanded message schedule back into the
  input buffer for full 64-byte blocks, so plain `sha1` gives wrong keys once `password + salt + counter` spans a full
  block (passwords around 25+ characters). The ≥ 30-character M1 fixture is the proof; a short-password fixture alone
  passes with the wrong algorithm.
- **Padding**: AES-CBC packed sizes are multiples of 16; the decoder must be fed exactly the payload, and the output
  limit stops at the unpacked size (the padding never reaches the user).
- **Solid + encrypted**: one IV per member in RAR5 (each member's packed data is encrypted separately), while the
  decoder state carries across members. libarchive's `rar5_solid_encrypted` and our fixtures pin it.
- **Per-entry passwords**: RAR allows different passwords per file (rare). One archive password, like 7z; a member that
  fails its check with the archive password is `WrongPassword` for that member only.
- **Zeroize** derived keys and the UTF-16 password buffer (`zeroize` is already a dependency).
- ❌ Never log a password, salt, or key; `LogPrivate` for names.

**Test plan**: TDD: right/wrong/no password for RAR5 content-encrypted (non-solid and solid), header-encrypted (browse
fails `Encrypted`, then `WrongPassword`, then lists), tweaked-checksum entries, the 30+ character password, RAR4 content
and header encryption (or their typed `Unsupported`), `lg2_count` over the cap; volume-layer tests mirror the
`header_encrypted_7z_*` ones (prompt at browse, LRU forgets); the Playwright spec via
`pnpm check desktop-e2e-playwright` (single-spec iteration per `test/e2e-playwright/CLAUDE.md`). Gates as before.

**DONE**: every encrypted fixture behaves per its golden for right, wrong, and no password; E2E green; branch pushed.

### M5: multi-volume sets and dimmed parts

**Scope**

- `volumes.rs`: naming schemes (RAR5 always `name.partN.rar` with the first part's zero padding; RAR4 new naming when
  main flag 0x10 is set, else old naming `name.rar`, `name.r00`…`name.r99`, `name.s00`…), sibling enumeration until the
  set ends (RAR5 end-of-archive header flag 0x1 "not last volume"; RAR4 end block `ENDARC_NEXT_VOLUME`, else the volume
  flag plus split-after flags), cap `MAX_VOLUMES` (10,000).
- A sibling-opener seam the parse and every read take alongside the first volume's source (a small trait, for example
  `VolumeSiblings::open(name) -> io::Result<Option<Arc<dyn ArchiveByteSource>>>`). The volume layer implements it: local
  parent → `LocalFileSource` on the sibling native path; remote parent → `VolumeByteSource` (plus the read-ahead
  decorator) on the sibling app path through the parent. ❌ Never `std::fs` for a remote parent (the
  `supports_local_fs_access` rule).
- Listing walks every volume's headers and merges them; a file spanning volumes is ONE entry with ordered data segments
  `(volume, offset, len)`; its unpacked size comes from the first header. Reads stream across segments, through
  decryption and decoding, and the CRC is checked over the whole file (RAR5 stores a per-volume CRC for split parts too;
  verify whatever the format offers).
- `ArchiveError::MissingVolume(String)` (the missing part's file name, `LogPrivate`), mapped through the exhaustive
  `to_volume_error` to a new typed `VolumeError` variant and `ListingErrorReason` (follow `NestedArchive`'s path through
  `friendly_error`), and through the copy engine's `map_volume_error` to a `WriteOperationError`, so both browsing and
  copying say which part is missing. English copy plus `@key` descriptions only (❌ no translations; David reviews the
  copy). Conversational, no "error"/"failed" (`docs/style-guide.md`).
- Index cache freshness: the key covers the first volume only today. Extend it so replacing or adding a later part
  invalidates (for example, include each part's size and mtime from the cheap stat / `get_metadata` the walk does
  anyway). Pick the simplest correct shape and document it.
- Dimmed continuation parts: a name-only predicate in `archive_format.rs` (`is_archive_continuation_name`) for
  `.partN.rar` (N > 1), `.rNN`, `.sNN`…, mirrored in `archive-paths.ts` with a parity test. Rows matching it render with
  the existing hidden-row dim (name and `FileIcon`'s `dimmed`), always, regardless of the show-hidden setting. Screen
  readers get a short description ("Part of a multi-part archive", copy for David to review). Enter behavior per
  Decision 4.
- The content watch (`src/watch/`) watches the first volume's file; check whether a change to another part refreshes the
  pane, and either make it or document the gap.

**Intentions**: open `movie.part1.rar` (or `backup.rar` with `.r00`, `.r01`) on a local disk or an SMB share and see the
whole set's contents; copy out a file that spans parts; get a clear, typed message naming the missing part when one is
gone. In the parent folder, the other parts sit dimmed like Total Commander shows them.

**Landmines**

- **Name generation from the first volume's spelling**: keep its case and its digit width (`part001`); old naming rolls
  `.r99` → `.s00`. Generate names, ❌ never list the directory and pattern-match (a remote listing is expensive, and a
  directory listing can't be trusted to be complete).
- **A set whose first volume is named like a continuation** (renamed by a user) isn't browsable by design; fine.
- **Solid multi-volume** (libarchive's `rar5_multiarchive_solid`): the solid stream crosses volume boundaries; the
  segment reader must be seamless under the decoder.
- **Encrypted multi-volume**: RAR5 header encryption applies per volume (each volume has its own encryption header); the
  password must reach every volume's parse.
- **Remote cost**: N volumes = N `get_metadata` + N header walks. Fine for tens of parts; note it for hundreds.
- **`.partN.rar` dimming is name-only**: a lone `something.part2.rar` that isn't part of a set is dimmed and
  unbrowsable. Accepted, documented.
- The FE row dim has an opacity/contrast check (`opacity_check.go`); reuse the existing classes, ❌ don't add a new
  opacity.

**Test plan**: TDD with the libarchive, rar-codec, and our `-v` fixtures: list the set, extract a spanning file
byte-identical, solid multi-volume, old naming (`.r00`), encrypted multi-volume, a deleted middle part → typed
`MissingVolume` at browse and at copy, a replaced part invalidates the cache, remote parent via `InMemoryVolume`
(including the missing-part case), the name predicate and FE parity test, a Vitest for the row dim, and (if the listing
surface changed) `desktop-e2e-linux` per the guide. Gates as before.

**DONE**: every multi-volume fixture lists and extracts per its golden locally and through a remote parent; missing
parts are typed end to end; parts dim in both views; docs updated; branch pushed.

### Close-out (lead, after M5)

Per the guide: fresh-eyes review rounds on THIS plan before M1; after M5, an adversarial conformance review against the
invariants below, a docs-audit agent over all commit bodies and touched `CLAUDE.md`s, `pnpm check --only-slow`
(backgrounded, once), strip milestone tags, land as one batch, then update issue #726 (answer its two open questions:
pure-Rust compcol, no UnRAR; first volume browsable, others dimmed) and file follow-ups: SFX `.exe`, Enter-jumps-to-
first-volume if Decision 4 was (a), the RAR3 streaming upstream PR if Decision 1 was (a), any perf follow-up, and the
ARM-filter gap upstream.

## Biggest risks

1. **compcol maturity**: two months old, 14 stars, breaking changes in minors. A decoder bug yields wrong bytes, which
   CRC catches but users see as "damaged". Mitigation: the goldens, differential checks against `unar`, the seam in
   `decode.rs`, the fuzz targets, and pinning the minor version. Fallback if it disappoints: rarchive (MIT, broader RAR
   coverage incl. ARM, claims faster than UnRAR) is the obvious second source; ❌ not without David's call.
2. **RAR3 whole-member buffering** (Decision 1).
3. **Throughput**: compcol's rar5 moves bytes one at a time through `VecDeque`s; unknown until M3 measures it.
4. **RAR4 crypto quirks** (SHA-1 variant, byte order), bounded by the stretch rule in M4.
5. **Hand-written parsers of hostile input**: mitigated by the libarchive hostile corpus, checked arithmetic, caps, and
   fuzzing from M2 on.
6. **Remote multi-volume and many-small-files archives**: round-trips; mitigated by the read-ahead decorator.

## Invariants register (the conformance review checks every one)

1. No RAR write path exists; `ArchiveFormat::Rar` is refused by `ensure_zip_writable` by type.
2. No UnRAR-derived code; every ported snippet has an attribution header and a `third-party-vendored.json` credit.
3. Every RAR entry name entering the tree passed `sanitize_entry_name`; extraction matches sanitized names only; a
   redirection target is never joined onto a path.
4. The parser does no I/O of its own; all bytes arrive through `ArchiveByteSource` (local or the parent's `read_range`),
   and sibling volumes open through the parent for a remote parent.
5. Every header-sized allocation is capped and fails `TooLarge` before allocating: header size, entry count
   (`MAX_TREE_NODES`), dictionary window, RAR3 buffered input, KDF iterations, volume count.
6. No compcol type or error escapes `rar/decode.rs`; its error enum is matched exhaustively.
7. Every extracted entry is integrity-checked (CRC32, tweaked CRC, or BLAKE2sp); a mismatch is `Corrupt`, or
   `WrongPassword` when an encrypted entry had a supplied password.
8. `Encrypted` only for a cipher we can decrypt; every other cipher is `Unsupported`. No classification by message text
   anywhere.
9. RAR 7's large-dictionary algorithm and RAR 1.5 are refused as `Unsupported` by name.
10. Decoding runs on the passed runtime's blocking pool, streams in `CHUNK_SIZE` chunks through the bounded channel, and
    stops when the reader drops.
11. `archive_format.rs` and `archive-paths.ts` agree on every suffix, the continuation rule, and writability (parity
    tests).
12. Continuation parts are never browsable archives and always render dimmed.
13. A missing volume is the typed `MissingVolume` end to end (listing reason and copy error), naming the part.
14. Docs describe the current state: `src/read/rar/CLAUDE.md` + `DETAILS.md` exist and are linked; `src/read/CLAUDE.md`,
    `src/read/DETAILS.md`, `crates/cmdr-archive/CLAUDE.md`, and `docs/architecture.md` name RAR; no milestone tags in
    code or docs.
