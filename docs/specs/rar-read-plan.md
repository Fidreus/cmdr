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
4. **Every entry name goes through `sanitize_entry_name`** (via `build_index`). The one-pass extractor resolves each
   wanted SANITIZED tree path to the entry index the tree kept for it (the later duplicate), and matches on that index.
   ❌ No second sanitizer, no raw-name lookups, no "first entry with this name" match.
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
  `open_read` of a non-solid entry is direct. So the planner's one-pass route is never worse on decode cost, and the
  per-archive solid flag never has to reach the name-only `is_sequential`. What it does cost, exactly as for every 7z
  today (non-solid 7z is `is_sequential` too): members land in archive order, and the one-pass write gets no per-file
  retry (`crates/cmdr-operations/src/transfer/DETAILS.md` § "Scope: streaming writes only"). Accepted for parity with
  7z. A selection of several top-level FILES rides one pass too since M6 (`sequential_batch.rs`).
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
writable like `.zip`, 4 (a) plain file, 5 beside the fixtures only. From review round 1: the PPMd model's up-to-256 MiB
stays the one documented exception for now, and the same follow-up issue asks compcol for a PPMd memory knob too; the
unknown-size output ceiling is ratio-based (a multiple of the packed size with a generous floor), M3 picks the numbers
and documents the why beside the constant (as built, M3 took the fallback instead: an unknown size refuses, see M3's "As
built"). The `sevenz.rs` discarded-prefix cancel gap is a pre-existing bug: M3b fixes it in its own commit with a
regression test, sharing the fix with RAR where it can. From review round 2, two more pre-existing one-pass gaps get the
same treatment (own commit, red test first): the copy engine's data pass returns `Ok` when the producer ends with
planned files never delivered (M2), and the 7z producer delivers the FIRST of two same-named entries while the tree and
`open_read` serve the later one (M3b).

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
2. **RAR5 dictionary cap** (blocks M3). The window is sized per M3's rule (the dictionary, shrunk toward the solid
   group's unpacked size but never below `min(dictionary, 8 MiB)`), so a 10 MB file in a 1 GB-dictionary archive
   allocates 16 MB. The cap only bites archives that really use a huge dictionary on huge data. (a) 1 GiB (compcol's own
   maximum; every archive up to `-md1g` opens), (b) 256 MiB (matches `XZ_MEMORY_LIMIT_KIB`; `-md512m`+ archives over 256
   MB refuse). Recommendation: (a), because WinRAR users do pick 1 GB dictionaries for big backups and the sizing rule
   keeps the common case small. Either way, RAR 7's `-md2g` / `-md4g` archives stay on the version-0 algorithm (the
   technote allows dictionary bits up to 15 = 4 GiB there) and refuse `TooLarge` only when a group's data is over the
   cap. The cap is per decoder: N concurrent reads can hold N windows.
3. **`.cbz` writable?** (blocks M2). Comic archives: `.cbr` (RAR), `.cb7` (7z), `.cbt` (tar) are read-only by format.
   `.cbz` is a zip: (a) writable like `.zip` (it's a user-assembled image archive; nothing breaks if a page is renamed),
   (b) read-only like `.docx` (new variant or `Ooxml`). Recommendation: (a).
4. **Enter on a dimmed continuation part** (blocks M5): (a) plain file (opens with the default app, like Total
   Commander), (b) jump into the set's first volume. Recommendation: (a) for this effort; (b) is a small follow-up.
5. **Fixture attribution place** (M1): license texts beside the fixtures (planner's call above) vs also listing them in
   `third-party-vendored.json` (whose contract is "material Cmdr ships"). Recommendation: beside the fixtures only.
6. **Enter on a comic archive** (non-blocking; M2 ships (a) unless David says otherwise). `archive-enter-policy.ts`
   classifies every `isArchive` row under the `zip` key (default Ask), so `.rar`, `.cbr`, `.cb7`, `.cbt`, and `.cbz` all
   join it with no FE change. (a) keep that; (b) a `comic` key defaulting to Open (a comic reader is what most people
   mean, like `ooxml`), which needs a settings-registry entry and its copy. Recommendation: (a); Ask already offers
   Open.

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
- **Exhaustive matches on `ArchiveFormat`** live only in `cmdr-fs` (`label`, `is_sequential`, `namer`) and
  `cmdr-archive` (`bytes_match_archive_magic`, `ArchiveIndex::parse`); the compiler flags those. On `EntryStore`:
  `open_read`, `spawn_subtree_extract`, and `zip_header_offset` (all in `index.rs`). ❗ The compiler does NOT flag the
  lists: the fuzz target's `FORMATS: [ArchiveFormat; 7]` array, the `every_label_round_trips_through_format_for_name`
  test list, the FE suffix arrays, and the error-text pins below. Elsewhere nothing switches on the format: the browser
  demo asks `is_archive_name` (so the continuation rule reaches it for free), `cmdr-operations/src/archive_edit/` only
  tests `== Zip`, the Ask Cmdr inspect tool prints `label()` (`apps/desktop/src-tauri/src/tools/read/inspect/` file
  `archive.rs`), and `file_system/volume/manager/archive_routing.rs`'s `format_for_name(..).unwrap_or(Zip)` runs only
  after a confirm (continuation parts return `None`, so the confirm never passes for them and the fallback stays
  unreachable; keep it that way).
- **Errors on the way to the user**: `to_volume_error` collapses `Unsupported` and `TooLarge` (and `NotAnArchive`) into
  `VolumeError::NotSupported`, and `Corrupt` into `IoError { raw_os_error: None }` (which `transport_fault` never
  retries). So the named refusals in this plan (`Unsupported("RAR 7 large dictionary")`, the caps) are log text; the
  user sees the generic "not supported" copy. That's fine for this effort; don't promise the name in UI copy. The copy
  engine maps archive failures to typed `WriteOperationError::Archive*` variants (`cmdr-operations/src/types/errors.rs`,
  `ArchiveNeedsPassword` is the model), except `NestedArchive`, which falls back to an English `IoError` message
  (`transfer/volume/transfer_error.rs`): ❌ don't copy that fallback for `MissingVolume`.
- **The one-pass copy path** (`cmdr-operations/src/transfer/volume/sequential_extract.rs`): a plan pass reserves every
  file, then a data pass writes members as the producer yields them. ❗ When the producer ends without error, the loop
  returns `Ok` even if planned files never arrived (only their name reservations get taken back), so a producer that
  silently skips a wanted member makes a copy "succeed" with files missing. The 7z producer can do that today.
- **Sidecars**: `build_index` takes a `SidecarLayout` per format (`sidecars.rs`); RAR is `SidecarLayout::None`, like 7z
  (RAR carries no AppleDouble convention).
- **Enter policy**: `apps/desktop/src/lib/file-explorer/pane/archive-enter-policy.ts` keys off `isArchive`, so RAR joins
  the `zip` key unchanged (Decision 6).
- **E2E archive fixtures** live in `apps/desktop/test/e2e-shared/archive-fixtures/`, copied per spec;
  `mcp-archive-password.spec.ts` expects `hidden.txt` + `notes.txt` under its one password.
- **In-flight branch**: Deflate64 + pure-Rust zstd for zip (`73f69034de`, not on `main` yet) touches `Cargo.lock`,
  `fuzz/Cargo.lock`, `THIRD-PARTY-NOTICES.md`, `third-party-packages.gen.json`, `test_fixtures.rs`, `read/DETAILS.md`,
  and the `archive_index` seeds. Rebase onto it when it lands and REGENERATE the lock files and notices (❌ never
  hand-merge generated files). A single-file compressed formats branch (`.gz`, `.xz`, … as one-entry folders) is also
  expected: it will add `ArchiveFormat` arms, `SUFFIXES` rows, and probably a variant; nothing here depends on "a bare
  `.gz` is not an archive", but keep the continuation-part check OUTSIDE the `SUFFIXES` loop (a guard before it), so a
  reshaped table can't drop it, and rerun the FE parity test after the merge.
- **Already RAR-aware elsewhere** (nothing to do): `native_drag/uti.rs` (`com.rarlab.rar-archive`), `binary-warning.ts`,
  `compress_estimate.rs` (incompressible), the search keyword map, `cmdr-about/src/sniff.rs`.
- **Fuzzing**: `fuzz/` is its own workspace with its own `Cargo.lock` (`fuzz-lock-in-step` keeps shared crates level)
  and `[patch.crates-io]`; the `archive_index` target parses each format from bytes (first input byte picks the format
  from `FORMATS`), `archive_entry_name` covers the sanitizer. Every target needs a `<target>.mutants.json` record or a
  reasoned `property-mutants-allowlist.json` entry (`pnpm check mutant-records`), and seeds in `fuzz/seeds/<target>/`.
  `cmdr-archive` has NO `fuzzing` feature yet; and since its public-module ceiling is exactly four (`boundary`, `read`,
  `volume`, `watch`, in `scripts/check/checks/index-crate-isolation-ceilings.go`), a seam must sit at the crate root
  behind the gate (gated items count apart), ❌ never as a `pub mod` under `read`.
- **Dimming precedent**: hidden rows dim through `rowIsHiddenDimmed` in `views/FullList.svelte` /
  `views/BriefList.svelte` and `FileIcon`'s `dimmed` prop (`.icon-wrapper.is-dimmed`, listed in `opacity_check.go`).
- **Error-reason precedent for a new typed archive failure**: `VolumeError::NestedArchive` →
  `ListingErrorReason::NestedArchive { path }` (`crates/cmdr-fs/src/volume/friendly_error/volume_error.rs:237`).
- **Checked-in binary fixtures precedent**: `crates/cmdr-archive/test-fixtures/` + `include_bytes!` consts in
  `src/test_fixtures.rs` (pub under the `testing` feature; the crate's public-surface ceiling in `index-crate-isolation`
  counts those, so keep the new ones `pub(crate)` unless the app's tests need them).
- **Crypto in `Cargo.lock`** (newer lines to pick, so nothing duplicates further): `aes 0.9.3`, `cbc 0.2.1`,
  `sha2 0.11.1`, `hmac 0.13.0`, `pbkdf2 0.13.0`, `sha1 0.11.0`, `blake2 0.11.0`, `crc32fast 1.5.0`. None of them is a
  direct `cmdr-archive` dependency today (`crc32fast` arrives transitively); each milestone adds what it uses.
- **BLAKE2sp has no crate API here**: `blake2 0.11.0`'s `new_with_params` takes only salt, persona, key size, and output
  size, so it can't set the fanout, depth, node offset, and node depth that BLAKE2sp's eight leaves and root need
  (verified by reading the 0.11.0 source, 2026-11-28). As built: `rar/checksum.rs` implements BLAKE2sp from its
  specification (RFC 7693's BLAKE2s plus the BLAKE2 paper's tree parameters), so nothing is ported and nothing needs a
  `third-party-vendored.json` credit; the RFC's `abc` vector and the `-htb` fixtures pin it.
- **DOS times precedent**: `zip.rs` parses through `parse_in(source, &TimeZone)` with `TimeZone::system()` at the entry
  point, so tests inject a fixed zone (`src/read/DETAILS.md` § "Entry times (zip)"). RAR4 does the same, and goldens
  record DOS times read in UTC.
- **Dev-dependencies**: `cmdr-archive` has no `serde_json` dev-dependency; the golden tests add it (already in
  `Cargo.lock`).

### compcol 0.8.0 fit (desk-checked from the crates.io source, 2026-11-28)

- **Version and health**: 0.8.0 published 2026-11-10 (≥ 3 days), MIT, zero non-optional deps, `no_std` +
  `#![forbid(unsafe_code)]`, MSRV 1.95 (we pin 1.100), so `cargo deny` should pass (MIT is allowlisted; confirm by
  running it in M3). Builds for `wasm32` (the browser demo links `cmdr-archive`). 14 GitHub stars, very active, fuzzed
  per decoder, differential-tested against UnRAR 7.23 per its README. Features to enable:
  `default-features = false, features = ["std", "rar2", "rar3", "rar5"]` (`rar3` pulls `ppmd`; `std` matches the sibling
  branch's `compcol` line, so a merge only unions feature lists).
- **API**: `compcol::Decoder::decode(&mut self, input, output) -> (Progress, Status)` and `finish(output)` over
  caller-owned buffers, `set_output_limit`, `reset`. State persists across calls. Fits our pump loop.
- **rar5**: needs the container's unpacked size (`with_unpack_size_and_window`) and window (`128 KiB << N` from the
  compression info). ❗ It CLAMPS the window to 1 GiB silently (then rounds up to a power of two) and allocates it
  eagerly (`vec![0; ws]`), so we refuse larger dictionaries before constructing. ❗ It rejects a filter whose block
  length exceeds `window / 2` as `Corrupt` (`read_filter`; filter blocks go up to 4 MiB), so shrinking the window below
  the dictionary can break a real archive (see M3's window sizing). A distance over the window is `InvalidDistance`.
  Solid groups: feed members' packed runs as one stream and call `add_file_boundary(offset)` per member (needed for x86
  filters); with a known unpack size it decodes past each member's last-block flag up to the declared total. It accepts
  all input into an internal queue and decodes only once a whole block (≤ 16 MiB) is queued, so the driver must feed
  small chunks and only when the decoder reports no progress. ❗ Its `set_output_limit` is the trait default (a no-op):
  the constructor's unpack size is the only output bound, and an unknown size (`u64::MAX`) has none. Filters: Delta, x86
  E8, E8E9; **ARM (type 3) is `Unsupported`**, raised when the filter applies, so after earlier bytes streamed
  (libarchive's `rar5_arm` fixture exercises it). No CRC/BLAKE2 verification (ours). Unknown-unpacked-size streams stop
  at the last-block flag.
- **`compcol::Error` is `#[non_exhaustive]`**: a cross-crate exhaustive match is impossible, so `decode.rs` needs a `_`
  arm (mapped to `Corrupt`). `Unsupported` also comes back when `Ppmd7::new`'s `try_reserve` fails, so it isn't always a
  format feature.
- **rar3** (RAR 2.9–4.x, `UNP_VER` 29/36): LZ + PPMd var. H + standard VM filters by fingerprint (custom VM programs →
  `Unsupported`), solid via `with_solid()` + `begin_solid_member(unpack_size)`, output bounded (~4.3 MiB), dictionary
  fixed at 4 MiB (covers every RAR3 dictionary), `set_output_limit` honored. ❗ **Input buffered whole per member**
  (Decision 1). ❗ **PPMd model memory is bitstream-sized**: each PPMd block with the reset flag allocates and
  zero-fills `(mem_byte + 1) MiB`, up to 256 MiB, from a byte inside the compressed stream we can't see before compcol
  does. So a hostile member can make one decoder hold ~256 MiB (about twice that while a reset replaces the model) and
  repeat the zero-fill per reset block. Bounded, but it's the largest allocation the plan can't cap itself.
- **rar2** (`UNP_VER` 20/26): incremental input, audio filter, but **no solid mode**: solid RAR2 → `Unsupported`. Needs
  `with_unpack_size` (a sizeless decoder refuses input). Its README admits the audio, long-match, and long-distance
  paths were never verified against a real RAR2 archive, and the current `rar` CLI can't make one, so rar2 rides on CRC
  alone.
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
- `checksum.rs`: CRC32 and BLAKE2sp (ported, see "BLAKE2sp has no crate API here").
- `volumes.rs`: naming schemes, sibling enumeration, the multi-volume segment reader.
- The fuzz seam is `crates/cmdr-archive/src/fuzzing.rs` at the CRATE ROOT
  (`#[cfg(feature = "fuzzing")] pub mod fuzzing;`, a new `fuzzing = []` feature, and the self dev-dependency that turns
  it on for dev builds, all like `crates/cmdr-nfs`), thin wrappers over the `pub(crate)` parsers in `read/rar/`.

Split further whenever `file-length` asks; ❌ don't bump it for a parser that could be two files.

## Milestones

Sized for one agent with ~400k tokens each: M1, M2, M2b, M3, M3b, M4, M5. Sequential. Each agent reads this plan, the
docs listed under its Scope, and reports in ≤ 350 words.

**Standard gates** (every code milestone; "gates" below means these plus the extras each lists):
`pnpm check --fast && pnpm check svelte-tests-related`, `pnpm check clippy`, the WHOLE
`cargo nextest run -p cmdr-archive` (the regression net for zip, tar, and 7z, since `EntryStore` dispatch, the format
table, and the source plumbing are shared), `-p cmdr-fs archive_format`, `-p cmdr-operations sequential`,
`pnpm check fuzz-compile` and `mutant-records`, and `pnpm check desktop-rust-listing-wasm` (the browser demo links
`cmdr-fs`'s format table and `cmdr-archive`).

**RAR5 has two `0x8` flags**: header flag 0x8 (common to every header) is "data continues from the previous volume";
file-header flag 0x8 is "unpacked size unknown". Every flag below says which set it belongs to.

### M1: fixtures, goldens, and the oracle harness

**Scope**

- Install RARLAB's macOS `rar` trial CLI (David approved): download the current arm64 macOS tarball from
  https://www.rarlab.com/download.htm into its own scratchpad dir, put `rar` in `~/.local/bin` (no brew, no repo copy),
  and record the version. Done: `rar` 7.23, plus `rar` 6.24 as `~/.local/bin/rar6`, because RAR 7 dropped `-ma4` and
  can't write RAR4 any more.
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
    refuse), a `-md2g` archive with tiny content (version 0, must open), a password over 127 characters (both formats
    truncate it), and a ~100 KB x86 executable compressed with a 4 MB+ dictionary (its E8 filter block must survive the
    window sizing; build it from our own code or synthesize E8-dense bytes, ❌ never copy a system binary, which isn't
    ours to publish). All test data obviously fake (`test_user_1`, `notes.txt`), per `AGENTS.md`.
  - What reality changed (2026-11-28): `rar`'s `-mc` has no ARM mode, so libarchive's `rar5_arm` is the ARM fixture;
    `rar` shrinks a dictionary to fit small input, so the `-md8g` and `-md2g` cases are hand-patched
    (`patched5_dict_8g_v1`, `patched5_dict_2g`); libarchive's `rar_filter` is 94 KB, so `cmdr4_x86` (`-mce+`) is the
    RAR4 VM-filter fixture. libarchive's `rar5_different_window_size`, `_different_solid_window_size`, and `_dirdata`
    turned out to be broken samples (`rar t` refuses them), and `rar5_bad_tables` turned out VALID (`rar` extracts it
    with a good CRC; libarchive and `unar` don't). The full list, the golden schema, and these findings:
    `crates/cmdr-archive/src/read/rar/DETAILS.md` § Fixtures.
  - Hand-patched hostile fixtures the later milestones name (a `..\evil.txt` name, a RAR4 header with `UNP_VER` 15, a
    hardlink to a later entry / a symlink / itself, two same-named entries, an unknown-unpacked-size entry, a
    `lg2_count` of 25): patch with equal length and recompute the header CRC (RAR header CRCs cover the name and the
    fields, so an unfixed patch only tests `Corrupt`). A later milestone may add one it finds missing, recording it the
    same way.
  - compcol's own RAR fixtures are inner payloads, not archives; don't copy them (they still serve as decoder references
    if M3 needs a minimal repro).
- License texts in `test-fixtures/rar/LICENSES/` (libarchive BSD-2, rgx Apache-2.0 + its NOTICE excerpt), and one
  provenance list (fixture → source URL/commit or the `rar` command) in `src/read/rar/DETAILS.md` § Fixtures. Create the
  `src/read/rar/CLAUDE.md` + `DETAILS.md` pair now (the sibling check wants both; a short `C.md` stub pointing at the
  `D.md` is fine) and link the `C.md` from `src/read/CLAUDE.md` so `docs-reachable` passes.
- **Golden manifests**: per fixture (per SET for multi-volume, named after the first part), a checked-in
  `*.expected.json`: path, is_dir, is_symlink (+ target, informational: the listing has no target field), size, mtime as
  Unix seconds (DOS times read in UTC), mode when recorded, encrypted, SHA-256 of content, and `password` when the
  fixture needs one; or `"error": "<ArchiveError variant>"` (`Corrupt`, `Unsupported`, `TooLarge`, `Encrypted`,
  `WrongPassword`, and from M5 `MissingVolume`) for fixtures that must fail. Generated by an `#[ignore]` oracle test
  (`rar_oracle_regenerate`) that runs `lsar -json` + `unar` and cross-checks with `7z l -slt` / `bsdtar -tvf` where they
  support the fixture. `lsar`, `unar`, and `7z` are already in `/opt/homebrew/bin` and `bsdtar` is the system one
  (checked 2026-11-28); a missing tool fails the ignored test with its name. Two oracles disagreeing is a flag in the
  report, not a silent pick. The pure tests from M2 on compare against these files. As built: RARLAB's `rar p` is a
  content oracle too (it's the reference; it supplies content where `unar` fails), Homebrew's p7zip has no RAR codec (so
  `7z` cross-checks listings and stored members only), and every known disagreement sits in a `KNOWN_GAPS` list with its
  reason (an unlisted or a closed gap fails the run).
- The oracle test reads fixtures from disk (`env!("CARGO_MANIFEST_DIR")`), so M1 adds no `test_fixtures.rs` accessors:
  unused `pub(crate)` items would trip clippy. M2 adds a `rar_fixture(name)` loader with its first user.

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

**Test plan**: the oracle test runs green locally (`cargo nextest run -p cmdr-archive rar_oracle --run-ignored all`) and
a second run leaves the goldens unchanged (deterministic output); `pnpm check --fast`, `pnpm check clippy`.

**DONE**: fixtures + licenses + goldens committed; the provenance list complete; `rar` version recorded; no Rust
production code touched (the oracle test and its dev-dependency only).

### M2: the format, routing, RAR5 listing, and stored reads

**Scope**

- `ArchiveFormat::Rar` in `crates/cmdr-fs/src/archive_format.rs`: suffixes `.rar` and `.cbr`; continuation-part rule
  (`.partN.rar` with N > 1 after stripping leading zeros → `None`; `.part1.rar`, `.part01.rar`, … → `Rar`); `label`
  `rar`; `is_sequential` true; `namer` Bytes. Update the round-trip and sequential tests.
- Adjacent bounded wins (same commit, same tables): `.cb7` → `SevenZ`, `.cbt` → `Tar(Plain)`, `.cbz` → per Decision 3.
  Mirror every suffix and the continuation rule in `archive-paths.ts` (`hasSupportedArchiveExtension` must return false
  for `x.part2.rar`, or `pathCrossesArchiveBoundary` and the Enter policy treat it as an archive), and add `.cbz` to
  `WRITABLE_ARCHIVE_SUFFIXES` only if Decision 3 is (a). The parity test reads the Rust `SUFFIXES` table by regex, so it
  can't see a rule written as code: put the continuation cases (names → browsable or not) in one checked-in case list
  that a Rust test and the Vitest both read, so the two implementations can't drift.
- Magic in `bytes_match_archive_magic`: RAR5 `52 61 72 21 1A 07 01 00`, RAR4 `52 61 72 21 1A 07 00`. Tests in
  `boundary_test.rs` (both, plus RAR 1.4 `RE~^` not matching). Until M2b, a RAR4 archive parses to
  `Unsupported("RAR 4")`.
- `src/read/rar/` per the module shape, RAR5 side: vint, header parse (main, file, service, encryption, end; extra
  records: file encryption, hash, high-precision time, version, redirection, Unix owner, service data), the header walk
  through `ArchiveByteSource` (single volume for now) with its read-ahead (Landmines), `RawEntry` production,
  `EntryStore::Rar`, the `ArchiveIndex::parse` arm (with `SidecarLayout::None`), and the `Rar` arms in
  `EntryStore::open_read`, `spawn_subtree_extract`, and `zip_header_offset`. Keep the walk and `RarStore`
  version-neutral so M2b only adds `v4.rs` and its arms.
- `checksum.rs`: CRC32 (add `crc32fast` as a direct dependency) and BLAKE2sp (ported, see the fresh-look note), so
  `-htb` entries verify too.
- Reading STORED (method 0), unencrypted, single-volume entries through `ArchiveEntryReader` with checksum verification,
  so F3 and copy-out work end to end for `-m0` archives.
- `rar::stream_subtree` for stored members ships here, not in M3b: because `is_sequential` is true from this milestone
  on, every FOLDER copy out of a RAR goes through `open_sequential_extract`. Stored members: seek, read, verify, in
  archive order, matched by the kept entry index (Loud rule 4; a duplicate-name test pins it). A wanted hardlink or file
  copy is served after the pass with an `open_read` of its target (simple, and correct for stored data; M3b may switch
  to teeing a decoded target if the re-decode cost matters, and says so). A wanted member the producer can't serve yet
  (compressed until M3/M3b, encrypted until M4, split until M5) sends a typed `Unsupported`; ❌ it never skips it.
- Close the engine-side net in its own commit, red test first: `extract_sequential_subtree`'s data pass fails typed (a
  source error naming the first missing file) when the producer ends with planned files still in `ExtractPlan`, instead
  of returning `Ok`. Pin it with a fake producer that drops one member, and keep `strategy_sequential_tests.rs` green.
- `ArchiveError` gets nothing new yet; fix its `NotAnArchive` doc/`Display` ("not a zip archive") to be format-neutral
  (no test pins that text today; grep before changing it anyway).
- The `archive_index` fuzz target gains `ArchiveFormat::Rar` (the `FORMATS` array; the compiler won't remind you) plus
  RAR5 seeds in `fuzz/seeds/archive_index/` (prefixed with Rar's selector byte); a new `rar_headers` target fuzzes the
  pure header parsers directly through the crate-root `fuzzing` seam, with its seeds and its `mutants.json` (or an
  allowlist entry while it only checks for crashes). `compcol` joins `fuzz/Cargo.toml`'s lock in M3, not now.
- `test_fixtures.rs`: the `rar_fixture(name)` loader (or `include_bytes!` accessors), `pub(crate)` unless the app's
  tests need one, plus a golden-manifest reader shared by every later milestone's tests.
- Docs: fill `src/read/rar/CLAUDE.md` + `DETAILS.md`; update `src/read/CLAUDE.md` module map, `src/read/DETAILS.md`
  (format list, magic list), `crates/cmdr-archive/CLAUDE.md` (formats line), `docs/architecture.md`'s archive line.

**Intentions**: after this milestone a RAR5 browses everywhere a zip does (local and remote parents, the pane, Ask
Cmdr's `inspect_file`, the browser demo if it lists archives), and every RAR5 listing matches the M1 goldens. Encrypted
and compressed entries list correctly and refuse to read with a typed `Unsupported` placeholder that M3/M4 replace.

**Landmines**

- **Sizes are attacker-controlled**: RAR5 vints are up to 10 bytes, and non-minimal ones are legal (RAR pre-allocates
  with `0x80` padding bytes), so accept padding but refuse an 11th byte or a 10th byte carrying more than bit 63; the
  header-size vint is at most 3 bytes (the technote's 2 MiB cap); the extra-area size, each extra record's size, and
  every name length must fit inside what's left of the header (`checked_sub`, libarchive's `extra_field_underflow`);
  `data_size` can point past EOF (`Corrupt` at read time, not parse time, unless it breaks the walk); 64-bit offset math
  is `checked_add`, never wrapping. Every header must advance the walk, or a zero-size header spins forever. A stored
  (method 0) entry whose packed and unpacked sizes differ (unencrypted) is `Corrupt`, so a stored read never delivers
  more than the declared size. Entry count enforces `MAX_TREE_NODES` like 7z does.
- **Header CRCs**: RAR5 header CRC32 covers the header from the size field; a mismatch is `Corrupt`.
- **Header order and size** (the M1 goldens encode both): the main header comes right after the signature (after the
  encryption header when there is one), else `Corrupt` at open, though libarchive tolerates its absence; a header too
  small to hold its type and flags (size 0) is `Corrupt` at open. That's why five libarchive "decoder" fixtures fail at
  open here.
- **Split and continuation flags**: in a single volume (or the first one), a file with header flag 0x8 ("continues from
  previous volume") is `Corrupt`; a file whose solid bit is set with no group start before it is `Corrupt` on read
  (libarchive refuses the same, at read time).
- **RAR5 Unix names with unconvertible bytes** carry them mapped to U+E080–U+E0FF plus a U+FFFE marker anywhere in the
  string (technote). Map them back to bytes and decode best-effort, or keep them; either way the sanitizer sees the
  final string.
- **Directories**: file flag 0x1. **Times**: mtime is Unix u32 (file flag 0x2) or the high-precision extra record
  (Windows FILETIME or Unix ns); `None` when nothing is recorded. **Modes**: host OS Unix (host 1) → low nine bits of
  the attributes; Windows → `None` (`ArchiveNode::mode` rules in `src/read/CLAUDE.md`).
- **Symlinks / hardlinks / file copies** (redirection record types 1–5): Unix symlinks, Windows symlinks, and junctions
  (types 1–3) all list as `is_symlink` and extract to nothing (the existing safety); an entry with a redirection record
  is a link even if it also has data, and that data never reaches a reader. Hardlinks and file copies (types 4–5) list
  as files, and reading one resolves to its target's data by SANITIZED name, resolved once at parse to an entry index:
  the target must be an EARLIER regular file (not a dir, not itself a link, so no chains or cycles); anything else →
  `Corrupt` on read. A redirection target is never joined onto a path.
- **Service headers** (`CMT`, `QO`, `ACL`, `STM`, `RR`) never become nodes. Quick-open is a possible future speedup
  only; ❌ don't trust it over the real headers.
- **An archive encryption header**: until M4, parse fails `Unsupported("RAR header encryption")`, ❌ not `Encrypted`:
  `Encrypted` maps to `NeedsPassword`, so the pane would open the `UnlockDialog`, and a typed password would loop
  straight back to the prompt (Loud rule 5). M4 switches it to `Encrypted`. Don't half-list. Content-encrypted entries
  list normally with `encrypted = true` and read as `Unsupported` until M4.
- **Continuation volumes in this milestone**: a multi-volume first part lists only what part 1 holds and marks split
  entries; reading a split entry is `Unsupported` until M5. Write that down in the DETAILS so nobody ships it as done.
- **Remote parents**: RAR headers sit at the FRONT, interleaved with data, so `TailCachedSource` doesn't help. A walk
  over many small files is one `read_range` per header unless something reads ahead. Put the read-ahead in the walk
  DRIVER (`walk.rs`): it already owns a buffer for the sans-IO parser, so fetch forward windows (for example 256 KiB
  growing to 1 MiB), parse every header the window holds, and drop the window when a skip lands past it. ❌ Not a
  decorator on the volume's source: `open_remote_source` builds ONE format-agnostic source that `load()` hands to both
  the parse and every entry read (`TailCachedSource` wraps all of them), so a forward cache there would double-buffer or
  re-fetch entry data and would need a per-format switch in the volume layer. Pin the fetch count with a test (the
  `CountingSource` in `source.rs`'s tests is the pattern).
- `ArchiveFormat` is matched exhaustively in several crates; the compiler lists them (the lists it doesn't flag are in
  the fresh-look section). `ensure_zip_writable` needs no change (and ❌ must not get one).
- The public-surface ceiling: new `pub` items may trip `index-crate-isolation`; prefer `pub(crate)`. Nothing in this
  effort needs a new root-level `pub` item outside the gated `fuzzing` / `testing` surfaces; if one seems to, it's a
  facade smell.
- **Budget**: if this still runs long, cut before the fuzz targets, push, and say so in the report; M2b picks them up.
  ❌ Don't skimp on the goldens or the hostile tests to fit.

**Test plan**: TDD per header type against the fixtures; listing tests compare every RAR5 fixture's tree to its golden
(paths after sanitizing, sizes, mtimes, modes, dirs, symlinks); stored-entry reads match the golden SHA-256, a corrupted
byte fails CRC as `Corrupt`, and a `-htb` stored entry verifies through BLAKE2sp (and fails on a flipped byte); the
hostile-name fixture quarantines; a hardlink pointing at a later entry, at a symlink, and at itself each fail typed; the
libarchive hostile RAR5 fixtures fail typed without panics; caps each have a test: an 11-byte vint, a 4-byte header-size
vint, an extra record overrunning its header, entries over `MAX_TREE_NODES` → `TooLarge`; a duplicated name serves the
later entry through both `open_read` and a folder copy; `ensure_zip_writable` refuses a `.rar` (and `.cbz` behaves per
Decision 3, with a write round trip if (a)); boundary magic tests; `format_for_name` tests incl. continuation parts and
comic suffixes; FE parity test and the shared continuation case list; volume-layer tests on a temp file AND through
`InMemoryVolume` as a remote parent (browse + stored read + a FOLDER copy-out, which exercises the one-pass route, plus
the read-ahead fetch count); the engine's missing-member net (red first). Fuzz both targets for a few minutes locally
(`pnpm check fuzz` per `fuzz/CLAUDE.md`). Standard gates.

**As built** (2026-11-28; the rar `DETAILS.md` is the canonical description):

- 46 of 63 RAR 5 sets list exactly like their golden, the 15 whose golden is an archive-level error fail with it, and
  the two header-encrypted ones refuse `Unsupported`. 57 entries read byte-identical; every other entry refuses typed.
  `golden_test.rs` pins both counts, and the read count only rises.
- Reality versus the plan: libarchive's `rar5_bad_tables` and `rar5_solid_window_grow` end with an end header that has
  no flags field, so a missing one reads as no flags. A recorded mode of `0o000` reads as `None`, as tar and 7z read it.
  A main header carrying a volume number (a later part opened on its own) refuses `Unsupported`. An unknown unpacked
  size lists as 0 for now; M3 revisits it with the decoder.
- The read-ahead window adapts instead of only growing: 64 KiB first, doubling (to 1 MiB) when a header straddles the
  end of a window that served several, a quarter (down to 4 KiB) after skipping a data area longer than the window. So
  12,000 small files list in a handful of ranged reads, and big files cost a few KiB per header.
- The one-pass producer plans every wanted member before sending the first, so a folder holding something it can't serve
  fails before writing anything.
- The golden reader and fixture loader live in `rar/golden.rs` (test-only), not `test_fixtures.rs`: it needs
  `serde_json`, a dev-dependency, and `test_fixtures.rs` also builds under the `testing` feature for the app.
- The fuzz targets shipped here: `archive_index` gained RAR (selector 12 after the rebase onto the batch that added LZ4,
  brotli, `compress`, LZH, and cab; appended so old seeds keep their format), and `rar_headers` drives the header parser
  and walk through the crate-root `fuzzing` seam, with one recorded mutant.

**DONE**: every non-hostile RAR5 fixture lists exactly like its golden; hostile ones fail typed without panics; stored
reads and stored folder copies work; RAR4 refuses typed; docs updated; branch pushed with `pnpm land -no-wait`.

### M2b: RAR4 listing and stored reads

**Scope**

- `v4.rs`: RAR4 block parse (marker, main, file, new sub-block, end; the old 0x75–0x79 blocks skipped by size), the
  Unicode-name decoder, DOS times through `parse_in`-style zone injection, wired into M2's walk, `RarStore`, and
  `stream_subtree`, replacing the `Unsupported("RAR 4")` placeholder. Stored RAR4 reads and folder copies work like
  RAR5's.
- RAR4 seeds for both fuzz targets; any fuzz work M2 cut.
- Docs: the RAR4 half of the rar `DETAILS.md`.

**Intentions**: M2's DONE bar, for RAR4.

**Landmines**

- **Header CRCs**: RAR4's `HEAD_CRC` is the low 16 bits of CRC32 over the header from `HEAD_TYPE`. A mismatch is
  `Corrupt`, except the RAR4 old-format quirks libarchive documents; follow the fixtures.
- **Sizes**: `HEAD_SIZE` below 7 or below its block type's fixed part is `Corrupt` (the walk must advance);
  `ADD_SIZE`/`HIGH_PACK_SIZE` 64-bit math is `checked_add`; `PACK_SIZE` past EOF is `Corrupt` at read time; the stored
  size rule and `MAX_TREE_NODES` as in M2.
- **Split flags**: file flag 0x01 ("continues from previous volume") in a single volume or the first one is `Corrupt`.
- **Main header**: flag 0x200 (`MHD_ENCRYPTVER`) adds one byte after the reserved fields; account for it or the CRC span
  is off.
- **Names**: file flag 0x200 means `OEM name \0 encoded Unicode`, decoded with RAR's high-byte compression scheme
  (libarchive's `read_header` documents it); 0x200 with NO zero byte in the name means the whole name is UTF-8; without
  0x200 the bytes are OEM (CP437-ish for a Windows host, usually UTF-8 for a Unix host). Decode best-effort like zip
  does, bound the Unicode decoder's output by `NAME_SIZE`, ❌ never panic on invalid bytes. RAR4 separators are `\`; the
  parser turns them into `/` (as built, see below).
- **Directories**: `(flags & 0xE0) == 0xE0` or the directory attribute bit. **Times**: a DOS date-time is the writer's
  LOCAL wall clock, so reuse `zip_times`' `wall_clock_to_unix`, plus the extended-time block (flag 0x1000) when present.
  **Modes**: host 3 (Unix) → low nine bits; Windows → `None`.
- **Symlinks**: a Unix symlink is host 3 + `S_IFLNK`; its target IS its (stored) data; `RawEntry` has no target field,
  so the listing doesn't read it. It extracts to nothing, like RAR5's.
- **Sub-blocks** never become nodes.
- **`MHD_PASSWORD` (main flag 0x80)**: `Unsupported("RAR header encryption")` until M4, as in M2.

**Test plan**: TDD per block type; every RAR4 fixture's tree matches its golden (including `rar_unicode`, `rar_windows`,
and DOS mtimes in UTC); stored RAR4 reads match SHA-256; a corrupted `HEAD_CRC` → `Corrupt`; the RAR4 hostile libarchive
fixtures (`rar_invalid1`, `rar_endarc_huge`, `rar_newsub_huge`, `rar_symlink_huge`, …) fail typed without panics;
`HEAD_SIZE` < 7 terminates; the `UNP_VER` 15 fixture lists (its read is M3's). Fuzz both targets with the RAR4 seeds for
a few minutes. Standard gates.

**As built** (2026-11-28; the rar `DETAILS.md` § "Format notes (RAR 4)" is canonical):

- 26 of 34 RAR 4 sets list exactly like their golden, the five whose golden is an archive-level error fail with it, and
  the three header-encrypted ones (`cmdr4_header_encrypted`, `rar_encryption_header`, `rar4_encrypted_filenames`) refuse
  `Unsupported`. 22 RAR 4 entries read byte-identical (79 with RAR 5's 57); every other entry refuses typed.
- Reality versus the plan: the parser turns RAR 4's `\` separators into `/` (every RAR tool shows them that way), so the
  quarantine list and the goldens see the same name as the tree. The old 0x75–0x79 blocks skip without a CRC check
  (their CRC spans differ per type and nothing in them is used; a wrong size lands on a checked header). A RAR 4 part
  without the first-volume flag refuses `Unsupported` only at a file continuing from an earlier part, since RAR before
  3.0 never set the flag. The golden for `rar_invalid1` lacked its odd second (`lsar` drops it and `7z` can't list the
  archive), so the oracle now falls back to RARLAB's `rar lt` for RAR 4 times, and the regenerated golden says :31.
- `ArchiveIndex::from_rar` builds the tree over a RAR parse, so tests parse through `rar::parse_in` in UTC; the entry's
  encryption is now `entry::Encryption` (`Rar5` record or `Rar4 { salt }`) for M4.
- Fuzz: `rar_headers` walks RAR 4 blocks after a RAR 4 signature (second recorded mutant), both targets gained RAR 4
  seeds, and `golden_test.rs` runs the fuzz body over every fixture. M2 had cut no fuzz work.

**DONE**: every non-hostile fixture, RAR4 and RAR5, lists exactly like its golden; branch pushed.

### M3: non-solid decoding through compcol

**Scope**

- Add `compcol` (`default-features = false, features = ["std", "rar2", "rar3", "rar5"]`) to `cmdr-archive` and to
  `fuzz/Cargo.toml`'s lock; run `cargo deny check`; regenerate the third-party notices
  (`pnpm check third-party-notices`) and commit them.
- `rar/decode.rs`: choose the decoder by version (RAR5 compression-info version 0 → `rar5`; RAR4 `UNP_VER` 29/36 →
  `rar3`; 20/26 → `rar2` non-solid only; 15 → `Unsupported("RAR 1.5")`; RAR5 version 1 (RAR 7's large-dictionary
  algorithm) → `Unsupported("RAR 7 large dictionary")` by name, ❌ never `Corrupt`, EXCEPT when compression-info bit
  0x100000 is set: that's version-1 dictionary bits over the version-0 algorithm (technote), so it decodes through
  `rar5` with the dictionary read the version-1 way (the technote counts bits from 1: N in mask 0x7c00, plus mask
  0xf8000's fraction in 32nds, rounded up to a power of two)).
- The decode pump: feed packed bytes in ≤ 64 KiB chunks from the entry's data segments, drain into `CHUNK_SIZE` outputs,
  bound output by the declared unpacked size (the `rar5` constructor's unpack size, since its `set_output_limit` is a
  no-op; `set_output_limit` for `rar3`; `with_unpack_size` for `rar2`), checksum at the end. Build it so M3b can feed a
  solid group through the same pump (a sequence of members, one decoder).
- Window sizing: `max(min(dictionary, 8 MiB), min(dictionary, next_pow2(group unpacked total)))`, at least compcol's 128
  KiB minimum, refused over the Decision 2 cap as `TooLarge` (constant `RAR5_WINDOW_LIMIT` beside `XZ_MEMORY_LIMIT_KIB`,
  its doc carrying why). For a non-solid entry the "group" is the entry itself. The 8 MiB floor exists because compcol
  refuses any filter block longer than half the window and filter blocks reach 4 MiB; a 128 KiB window would turn a 100
  KB executable's x86 filter into `Corrupt`.
- RAR3 buffered-input cap per Decision 1 (`RAR3_MAX_BUFFERED_INPUT`, `TooLarge` over it, checked against the header's
  packed size BEFORE reading).
- Unknown unpacked size (RAR5 file flag 0x8) for a non-solid entry: see Landmines.
- Error mapping from compcol (`Unsupported` → `Unsupported`, e.g. the ARM filter or a custom VM program;
  `OutputLimitExceeded` / `Corrupt` / `UnexpectedEnd` / Huffman/distance errors → `Corrupt`; the required `_` arm →
  `Corrupt`).
- `stream_subtree` serves compressed NON-solid members (decode each wanted one alone; seek past unwanted ones). Solid
  members keep M2's typed `Unsupported` until M3b.
- Extend the `archive_index` fuzz target to read compressed RAR entries (it already reads the first files bounded), and
  add compressed seeds.

**Intentions**: every unencrypted, non-solid, single-volume fixture extracts byte-identical to its golden, through
`open_read`, the one-pass extractor, and the volume layer (local and remote), with peak memory bounded by the window
plus channel.

**Landmines**

- **Feeding discipline**: rar5 swallows all input given; only feed more after a call that made no output progress, or
  the queue grows with the compressed size. Pin it with a `CountingSource` test that a large compressed member never has
  more than one compressed block (≤ 16 MiB, which rar5 must hold whole) plus a chunk read ahead.
- **rar3 is decode-on-`finish`**: feed the whole (capped) member, then call `finish` repeatedly to drain; `decode` calls
  after the first `finish` drain too.
- **Unknown unpacked size** (the size field is present but must be ignored): there's NO output bound at all (the window
  doesn't bound output, and rar5 has no working `set_output_limit`), and the tree can't tell the copy engine's space
  check how big it is, so it's a silent decompression bomb. Read until compcol's last-block flag under our own ceiling
  (`RAR_UNKNOWN_SIZE_OUTPUT_LIMIT`, ratio-based per the decisions above, `TooLarge` past it, the numbers and their why
  in its doc); inside a solid group with later members it's `Unsupported` (no way to place the next file boundary; M3b
  enforces it). libarchive refuses these files outright, which is the fallback if the ceiling gets awkward. Check how
  `ArchiveNode.size` and the copy scan treat the unknown size.
- **PPMd memory** (rar3): up to ~256 MiB per decoder from a byte in the stream (see the compcol notes); the 256 MiB RAR3
  input cap plus this plus the window is the worst case per concurrent read. Record it in the rar `DETAILS.md`, and ask
  for a `max_ppmd_memory` knob in the same upstream issue as Decision 1.
- **compcol silently clamps windows**: always pass a validated window; a test with a fixture whose dictionary exceeds
  the cap must fail `TooLarge` before any allocation.
- **Late integrity failure**: CRC mismatches arrive after bytes were streamed; the copy engine already handles a late
  stream error for 7z/ZipCrypto. Verify a mid-copy `Corrupt` leaves no partial destination
  (`crates/cmdr-operations/src/transfer/volume/DETAILS.md`).
- `compcol::Error` will grow variants and is `#[non_exhaustive]`, so the compiler can't flag a new one: name every
  current variant explicitly in `decode.rs`, map the `_` arm to `Corrupt`, and re-read the enum on every compcol bump
  (say so in the `decode.rs` doc comment).
- Browser demo build: compcol is `no_std`; the wasm check in the standard gates covers it.

**Test plan**: TDD per decoder path against the fixtures: rar5 normal/best/different windows, rar4 normal/PPMd/VM
filters, rar2 if a fixture exists, ARM → `Unsupported`, RAR 7 header → `Unsupported`, the `UNP_VER` 15 fixture →
`Unsupported`, over-cap dictionary → `TooLarge` before allocating, an over-cap RAR3 packed size → `TooLarge` before
reading, the `-md2g` fixture opens, the x86-filter fixture extracts under the window floor, the unknown-size fixture
stops at the ceiling, a flipped compressed byte → `Corrupt` (never wrong bytes delivered as success), every hostile
fixture per its golden (most of libarchive's "decoder" ones refuse at open under our strict parser, so the fuzz target
carries the decoder-side hostility; `rar5_bad_tables` must decode byte-identical, as RARLAB's `rar` does) with no panic
and bounded memory; bounded-chunk test; feeding-discipline count; concurrent independent reads of two non-solid entries;
a mid-copy `Corrupt` leaves no partial destination; a folder copy of a compressed non-solid archive (one-pass, decodes
only wanted entries, counted); remote parent via `InMemoryVolume`. Standard gates plus `cargo deny check`, the
third-party-notices check, and `fuzz-lock-in-step`.

**As built** (2026-11-28; the rar `DETAILS.md` § "Decoding" is canonical):

- 121 entries read byte-identical (79 before), 39 archives copy out whole one-pass; every other entry refuses typed and
  only as its golden says or because it's encrypted, split, or a solid group's later member (`golden_test.rs` checks
  each refusal's reason). A solid group's FIRST member decodes alone, so it reads already.
- Reality versus the plan: **unknown size took the fallback**: it refuses `Unsupported`, no output ceiling. The listing
  says 0 bytes, and the copy engine holds every stream to its declared length (`source_reads.rs`, and the one-pass
  extract's `StreamLength::Known(size)`), so streaming the real bytes would fail every copy as "source changed"; serving
  them needs an unknown size carried to `StreamLength::Unknown` through `RawEntry` and `ArchiveNode` (a follow-up if
  anyone has `rar -si` archives). **`rar5_bad_tables` refuses `Corrupt`**: its bit-length table is oversubscribed and
  its main table empty; RARLAB's `rar` decodes it anyway, compcol, libarchive, and `unar` don't, and matching `rar`
  would take UnRAR's source. Both goldens now say so.
- `cmdr5_two_blocks` (8 MB in two compressed blocks, 40 KB packed) is the feeding-discipline and late-damage fixture;
  the pump's feed size is a test hook so a 1 KiB feed shows the decoder holds one block plus one feed.
- A late `Corrupt` lands nothing in a real copy (`cmdr-operations`' `strategy_sequential_tests.rs`).

**DONE**: every unencrypted, non-solid, single-volume fixture extracts byte-identical to its golden; deps, deny, and
notices green; branch pushed.

### M3b: solid groups, the one-pass decoder, and the 7z one-pass fixes

**Scope**

- Solid groups: a group is a maximal run of entries where each later member carries the solid flag (RAR5
  compression-info bit 6, i.e. mask 0x40; RAR4 file flag 0x10; RAR4 main-header solid flag too). Entries with no data
  (directories, links, service headers, which are never solid) neither start nor break a run. `open_read` of a solid
  member decodes from the group's start, discarding earlier members through the same decoder (rar5: one continuous
  stream + `add_file_boundary`, unpack size = the group's sum; rar3: `begin_solid_member` per member). For the window,
  use the MAX dictionary across the group's members and the group's unpacked total (libarchive's
  `solid_window_grow`/`_shrink` fixtures; libarchive never shrinks a solid window either; its
  `different_solid_window_size` is a broken sample, so `cmdr5_solid_groups` and a window-varying test of our own cover
  that case).
- **Cancel during discard**: discarding a solid prefix (and draining an unwanted solid member in `stream_subtree`) sends
  nothing, so the send-fails cancel path never fires; a hostile or merely big prefix (gigabytes of declared output)
  would keep a blocking thread busy after the user closed F3. Check the channel (`Sender::is_closed()`) per discarded
  chunk and stop. `sevenz.rs` drains to `io::sink()` with the same gap (three sites in `stream_subtree` and its
  neighbor); fix it in its own commit with a regression test, per the decisions above.
- **Duplicate names in the 7z one-pass**: the tree keeps the LATER of two same-named entries ("later duplicate wins",
  `index.rs`), but `sevenz.rs::stream_subtree` serves the FIRST stream entry whose sanitized name is wanted
  (`wanted.remove`), so a folder copy and F3 can disagree. Write a red test first to confirm it, then fix it in its own
  commit (record the kept entry's stream index in `SevenZStore` at parse if it doesn't already, and match on that, as
  M2's RAR producer does).
- `stream_subtree` over solid groups: walk entries in archive order; seek past unwanted non-solid entries without
  decoding; decode a solid group only through its last wanted member; early stop; consumer-drop cancels (the `SubtreeTx`
  send-fails path plus the discard check above). Wanted hardlinks keep M2's serve-after-pass route unless re-decoding a
  solid target proves costly; if so, tee the target's output during the pass instead, and test whichever ships.
- **Automatic readers turn O(prefix) into O(n²)**: find every caller that reads archive members without the user asking
  for that one file (media tags, `cmdr-about`'s sniff, previews, Ask Cmdr's `inspect_file`). Looping one of them over a
  solid RAR re-decodes the prefix per member; make each one skip solid RAR members or go through the one-pass route.
- Measure throughput: generate a ~200 MB mixed corpus locally (not committed), compare our extract against `unar` for
  RAR5 normal, RAR5 solid, and RAR4 normal, and record it in `docs/notes/` (linked from the rar DETAILS). If rar5 is far
  slower than `unar` (say under a third of its speed), file it as a follow-up with numbers; don't fix compcol in this
  milestone.
- Solid seeds for the `archive_index` fuzz target.

**Intentions**: every unencrypted single-volume fixture, solid or not, extracts byte-identical to its golden; a folder
copy out of a solid archive decodes each group once; closing F3 mid-prefix frees the thread; and 7z's one-pass matches
its tree.

**Landmines**

- **RAR5 x86 filters in solid groups need file boundaries**, or only the x86 member corrupts (compcol's own test pins
  this); the CRC check catches it, but don't rely on that.
- **Unknown size inside a solid group** with later members is `Unsupported` (M3's landmine).
- **Per-entry `open_read` in a big solid archive is O(prefix)** by nature; that's why `is_sequential` is true. Don't try
  to cache decoder state across reads in this effort.
- The 7z fixes change a shipped producer: run the whole `cmdr-archive` suite and the `cmdr-operations` sequential tests
  after each.

**Test plan**: rar5 solid and `-s<N>` groups, the growing and shrinking solid-window fixtures, rar4 solid, solid reads
of the first, a middle, and the last member; dropping the reader mid-prefix stops the decode (a counting test on the
discard loop), for RAR and for 7z (red first); the 7z duplicate-name red test, then green; one-pass decode-count test
(`CountingSource`, as `multiformat_test.rs` does for 7z): a solid subtree decodes its group once, a non-solid subtree
decodes only wanted entries; a hardlink whose target sits in a solid group; each automatic reader over a solid RAR stays
O(group) (`CountingSource`); remote parent via `InMemoryVolume`. Standard gates.

**As built** (2026-11-28; the rar `DETAILS.md` § "Solid groups" is canonical):

- 157 entries read byte-identical (121 before), 48 archives copy out whole one-pass (39 before); every other entry
  refuses typed only as its golden says or because it's encrypted, split, or behind such a member in its group.
- Reality versus the plan: RAR 4's main-header solid flag only says the archive has groups; the per-file flag decides
  membership (as in libarchive), so the walk records each regular file's `group_start` and never reads the main flag. A
  stored member or RAR 2 data inside a solid group refuses `Unsupported` (compcol's `rar2` has no solid mode, and no
  writer we know puts stored data in a group). Hard links keep the serve-after-pass route, re-decoding a solid target's
  prefix (rare: only `rar -oh`; a tee would buffer the target); `cmdr5_solid_links` pins it.
- **The 7z fixes found more than the plan said**: sevenz-rust2 0.25's `for_each_entries` treats `false` as `SkipBlock`
  (abandon this block, decode every later one), so "stop at the target", the subtree's early stop, and its cancel never
  stopped; both producers now use `EntryDecision::Stop`. The compressed-tar producers had the same discard gap and got
  the same fix (`reader::discard`). A duplicated 7z name could even serve both entries concatenated through `open_read`;
  both producers now match the kept entry by index. Compressed tar still serves the FIRST of two same-named members
  while its tree shows the later (a follow-up).
- **Automatic readers**: only Ask Cmdr's `inspect_file` reads archive members unasked (up to 200 paths, each extracted
  alone). Media tags, `cmdr-about`'s sniff, and icons read local files only. Routing an `inspect_file` batch through one
  pass needs a "these members" extract on the volume, which is new public surface over `cmdr-archive`'s
  `index-crate-isolation` ceiling; it's the same capability the close-out's multi-file-selection follow-up needs, so it
  joins that follow-up instead. Until then the inspect runner bounds how many reads start (4 at a time, 5 s each, 20 s a
  call), but an abandoned path still decodes its prefix to its first chunk.
- The perf note is `docs/notes/rar-decode-throughput-2026-11-28.md` (throughput notes live in `docs/notes/`, resource
  use in `performance/`): RAR 5 83 MB/s, RAR 5 solid 69 MB/s (0.42x `unar`'s decoder, above the one-third bar), RAR 4
  214 MB/s.
- The oracle now writes goldens in oxfmt's layout (`golden::golden_text`), so a regenerate is a no-op.

**DONE**: all unencrypted single-volume fixtures extract byte-identical to goldens through every route; both 7z fixes
landed with their red tests; perf note committed with numbers; branch pushed.

### M4: encryption (RAR5, then RAR4)

**Scope**

- Add the RustCrypto crates (versions already in `Cargo.lock`, newer lines): `aes`, `cbc`, `sha2`, `hmac`, `pbkdf2`
  (maybe unused, see below), `sha1`.
- RAR5 content encryption: the file encryption extra record (version 0 = AES-256; flags: password check present, tweaked
  checksums; `lg2_count`; 16-byte salt; 16-byte IV; 12-byte check value = 8-byte check + 4-byte checksum).
  PBKDF2-HMAC-SHA256 (password as UTF-8, truncated to 127 bytes) with `2^lg2_count` iterations gives the key; continuing
  the SAME chain 16 more iterations gives the hash key, 16 more the password check (XOR-folded to 8 bytes). The check
  value exists only with encryption flag 0x1, and its last 4 bytes are the first 4 of SHA-256 over the first 8: when the
  flag is clear, or the value is all zeros or fails its own SHA-256 tail, there's no verdict at open and the data
  checksum (or a decoder error) decides later. Otherwise compare → deterministic `WrongPassword` at open, before any
  decode. AES-256-CBC over the packed data (padded to 16), decrypt in the pump before the decoder.
- Tweaked checksums (encryption flag 0x2): the stored CRC32 is HMAC-SHA256(hash key, CRC32 as 4 LE bytes) XOR-folded to
  32 bits, and a BLAKE2sp digest is HMAC-SHA256(hash key, digest); verify in the converted form, or every encrypted file
  "fails" its CRC.
- RAR5 header encryption (archive encryption header right after the signature): every later header is
  `16-byte IV + AES-256-CBC(header, padded to 16)`, with ONE salt for all headers of the volume; the parse needs the
  password (`Encrypted` without, `WrongPassword` on a check mismatch, or on a header CRC failure of the first decrypted
  header when there's no usable check value), exactly like a header-encrypted 7z, through the existing
  `password_snapshot()` at parse. Decrypt the first block to learn the header size, then apply the same 3-byte / 2 MiB
  header-size cap before reading the rest.
- Caps: `lg2_count` ≤ 24 (refuse higher as `TooLarge`, per Invariant 5; 2^24 is already seconds of CPU; rarchive uses
  the same ceiling). Cache the derived keys per `(salt, lg2_count)` within one parse/read so a 10k-entry archive sharing
  one salt derives once (and per archive volume instance, wiped with `Zeroizing`). The KDF loop runs on the blocking
  pool and checks for cancellation every few thousand iterations.
- **KDF CPU per operation**: salts are per entry in content encryption, so a hostile archive can give each of 10k
  entries its own salt at `lg2_count` 24: a subtree copy then costs hours, and a RAR4 header-encrypted listing (a salt
  per header, fixed 2^18 SHA-1 rounds each) costs minutes before the pane shows anything. Cap distinct derivations per
  parse (`TooLarge` past it) and make the one-pass producer's derivations cancellable like its decoding. M5 adds one
  derivation per volume for a header-encrypted set (each volume has its own salt), so size the cap with that in mind or
  count per-volume header keys separately, and say which in the doc beside the constant.
- RAR4 AES-128 (if it stays cheap; budget about a quarter of the milestone): KDF = SHA-1 over 0x40000 rounds of
  `UTF-16LE(password, at most 127 characters) + 8-byte salt` followed by a 3-byte LE round counter (a separate update),
  IV bytes sampled every 0x4000 rounds, key from the final digest with RAR's word byte order (references: rarchive MIT,
  the technote). File flag 0x04 + salt flag 0x400; header encryption via main flag 0x80 (each header preceded by a
  salt). No verifier: a wrong password shows as a decoder error mid-stream or a CRC mismatch at the entry end (late,
  like ZipCrypto), or a header CRC failure at parse → `WrongPassword` when a password was supplied. If it can't go green
  in budget, RAR4-encrypted entries stay `Unsupported` (never a prompt), and a follow-up issue records why.
- **A decoder error on an encrypted entry with a supplied password is `WrongPassword`**, not only a CRC mismatch: a
  wrong key feeds compcol garbage, which usually fails as `Corrupt` long before the CRC (RAR4 always, RAR5 when no check
  value decided at open).
- RAR 2.0's proprietary cipher (`UNP_VER` below 29 with the encrypted flag, so 20 and 26 too; 1.3/1.5 ciphers below
  that) → `Unsupported`.
- Switch the M2 placeholders: header-encrypted archives now fail `Encrypted` without a password (the browse prompt), and
  content-encrypted entries read (or fail `Encrypted` without a password, the copy prompt) through `open_read` and
  `stream_subtree` alike.
- E2E: extend the archive-password Playwright spec (`apps/desktop/test/e2e-playwright/mcp-archive-password.spec.ts`)
  with a header-encrypted RAR5 (browse prompt) and a content-encrypted one (copy prompt). Their fixtures go in
  `apps/desktop/test/e2e-shared/archive-fixtures/` beside `locked.7z`, holding the spec's `hidden.txt` + `notes.txt`
  under its password (make them with `rar` in M1 or here, and record the command in the rar `DETAILS.md` § Fixtures).

**Intentions**: a password-protected RAR behaves exactly like a password-protected 7z in the UI: the same prompt, the
same wrong-password retry, the same "remember for this archive" lifetime; no UI changes.

**Landmines**

- **The KDF chain**: computing key, hash key, and check as three separate `pbkdf2` calls costs three times the work; run
  the HMAC iteration loop once (it's one SHA-256 block of output) and capture the three values. That's why the `pbkdf2`
  crate may end up unused (then don't add it).
- **RAR4's SHA-1 variant**: RAR 2.9's KDF hashes with a SHA-1 that writes its expanded message schedule back into the
  input buffer for full 64-byte blocks it hashes straight from that buffer, so plain `sha1` gives wrong keys once
  `UTF-16LE(password) + salt` reaches 64 bytes (28+ characters; rarchive's `rar4/crypt.rs` documents the rewrite). The ≥
  30-character M1 fixture is the proof; a short-password fixture alone passes with the wrong algorithm.
- **Password truncation**: RAR5 uses at most 127 bytes of the UTF-8 password, RAR4 at most 127 characters; skip the
  truncation and every long password is "wrong". The > 127-character M1 fixture pins it.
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
and header encryption (or their typed `Unsupported`), the > 127-character password, `lg2_count` over the cap →
`TooLarge`, more distinct salts than the derivation cap → `TooLarge`, a shared salt derives once (counted), a dropped
reader stops a running KDF, a wrong password on a check-less entry → `WrongPassword` (decoder error and CRC paths both),
a RAR 2.0-encrypted entry → `Unsupported` (never a prompt), and a folder copy of an encrypted solid archive;
volume-layer tests mirror the `header_encrypted_7z_*` ones (prompt at browse, LRU forgets); the Playwright spec via
`pnpm check desktop-e2e-playwright` (single-spec iteration per `test/e2e-playwright/CLAUDE.md`). Standard gates.

**As built** (2026-11-29; the rar `DETAILS.md` § "Encryption" is canonical):

- RAR 5 content, RAR 5 headers, and RAR 4 content and headers all decrypt, long and over-127 passwords included. 197
  entries read byte-identical (157 before), 64 archives copy out whole one-pass (48 before); all five header-encrypted
  sets list. Every encrypted entry asks `Encrypted` with no password and refuses `WrongPassword` with a wrong one, by a
  read and a folder copy alike (`golden_test.rs`); `lg2_count` 25 stays `TooLarge` and libarchive's per-file `d.txt`
  stays `WrongPassword`. A new `patched5_no_check` (every check value zeroed) pins the check-less blame path.
- Reality versus the plan: **neither `pbkdf2` nor `hmac` is a dependency**. Both KDFs run on the hash crates' raw
  compression functions (`sha2::block_api::compress256`, `sha1::block_api::compress`): HMAC over a one-block message is
  two compressions once the pads are compressed, and the generic `Digest` plumbing, monomorphized unoptimized in a debug
  build, made the golden tests time out. RAR 4's quirky SHA-1 is a small `Sha1Stream` of ours (credited to rarchive).
  The workspace gains `[profile.dev.package.sha1] opt-level = 3` beside the existing `sha2` one.
- **Passwords truncate to 127 characters in both formats** (the plan said 127 bytes for RAR 5); the ASCII fixtures can't
  tell the two apart, and characters match `rar`'s own warning.
- **Keys aren't cached per volume instance**, only per operation (a listing, a read, a one-pass extract): the index
  cache outlives the password's "remember for this archive" lifetime, so keys there would outlive a forgotten password.
  A RAR 5 read costs one 2^15 derivation (a few ms optimized).
- **Solid + encrypted RAR 5 needed a framer**: each member's packed data is padded to 16 bytes, and the run decodes as
  one stream, so `decode::BlockFrame` follows each padded member's block sizes and drops the padding.
- `RAR_KDF_MAX_DERIVATIONS` is 64 distinct keys per operation. M5: each header-encrypted volume brings its own salt, so
  the multi-volume walk gives per-volume header keys their own bound (`MAX_VOLUMES`), separate from this cap.
- E2E: `locked.rar` (`-hp`) and `encrypted.rar` (`-p`) join `mcp-archive-password.spec.ts`, which now runs each prompt
  test per archive (4 tests, green).

**DONE**: every encrypted fixture behaves per its golden for right, wrong, and no password; E2E green; branch pushed.

### M5: multi-volume sets and dimmed parts

**Scope**

- `volumes.rs`: naming schemes (RAR5 always `name.partN.rar` with the first part's zero padding; RAR4 new naming when
  main flag 0x10 is set, else old naming `name.rar`, `name.r00`…`name.r99`, `name.s00`…), sibling enumeration until the
  set ends (RAR5 end-of-archive header flag 0x1 "not last volume"; RAR4 end block `ENDARC_NEXT_VOLUME`, else the volume
  flag plus split-after flags), cap `MAX_VOLUMES` (10,000).
- A sibling-opener seam the parse and every read take alongside the first volume's source (a small `pub(crate)` trait,
  for example `VolumeSiblings::open(name) -> io::Result<Option<Arc<dyn ArchiveByteSource>>>`, `None` = the part isn't
  there; any other failure stays an `io::Error`, so a dropped SMB session never reads as a missing part). The volume
  layer implements it: local parent → `LocalFileSource` on the sibling native path; remote parent → `VolumeByteSource`
  on the sibling app path through the parent (`get_metadata` for its size, then ranged reads; both bridge through
  `block_on` on the host runtime, as `VolumeByteSource` does, since the walk runs on the blocking pool). ❌ Never
  `std::fs` for a remote parent (the `supports_local_fs_access` rule). Sibling paths come from app-path arithmetic on
  `archive_path` (its parent plus the generated name), crossing to native once per sibling, ❌ never `std::path` surgery
  (`crates/cmdr-archive/CLAUDE.md`).
- **How the seam travels**: `ArchiveVolume` already holds `parent` + `archive_path`, so it builds the opener itself; ❌
  no constructor change, no routing change, and the host's LRU stays one volume per set (every read re-resolves, so
  eviction stays safe). Pair the opener with the source in ONE value wherever a source is passed today (`load()`'s
  return, `open_read`, `open_subtree_extract`, `item_xattrs`), so a call site can't forget it. ❌ Don't capture sibling
  sources inside the cached `ArchiveIndex`: it outlives reads, so it would pin one open file per part (or an `Arc` to
  the parent per part) for as long as it's cached; open siblings lazily per read and drop them with it.
- **`ArchiveIndex::parse` callers**: the two cache entry points, `cmdr-operations/src/archive_edit/` (three zip-only
  calls), the fuzz target, and tests. Keep `parse(source, format, password)` as the single-file entry and add a
  sibling-aware one (or an input struct) that the cache calls; other formats ignore the opener.
- Listing walks every volume's headers and merges them; a file spanning volumes is ONE entry with ordered data segments
  `(volume, offset, len)`; its unpacked size comes from the first header. Reads stream across segments, through
  decryption and decoding. RAR5's per-part CRC32 (and BLAKE2sp hash record) covers that part's PACKED data for every
  part but the last, and the last part's covers the whole unpacked file (technote): verify each segment as it's read,
  then the whole file. Each continuation header must match the entry it continues (same name, "continues from previous"
  flag set, sizes consistent), or it's `Corrupt`; `checked_add` the segment lengths.
- Verify each sibling is the volume it claims: its main header has the volume flag, and RAR5's volume number (absent
  only in the first part) or RAR4's end-block volume number, when recorded, equals its position; a mismatch is
  `Corrupt`. Sibling names derive only from the first volume's own file name, ❌ never from anything inside the archive
  (RAR5's metadata record carries an "original archive name"; ignore it).
- `ArchiveError::MissingVolume(String)` (the missing part's file name, `LogPrivate`), mapped through the exhaustive
  `to_volume_error` to a new typed `VolumeError` variant and `ListingErrorReason` (follow `NestedArchive`'s path through
  `friendly_error`), and through the copy engine's `map_volume_error` (`transfer/volume/transfer_error.rs`) to a NEW
  typed `WriteOperationError` variant modeled on `ArchiveNeedsPassword` (❌ not `NestedArchive`'s English `IoError`
  fallback), so both browsing and copying say which part is missing. The full touch list, since only some of it is an
  exhaustive match: `ArchiveError`'s `ErrorLogText`; `VolumeError`'s log text (`crates/cmdr-fs/src/volume/error.rs`) and
  `transport_fault.rs` (a fact about the data, never a fault); `friendly_error`; Ask Cmdr's live listing
  (`apps/desktop/src-tauri/src/tools/read/listing/live.rs`); FE `listing-error.ts` (the reason list),
  `listing-error-messages.ts`, `friendly-error-matrix.ts`, `mutation-error-messages.ts`, `transfer-error-messages.ts`,
  the dialog-gallery fixtures, and `pnpm bindings:regen`. English copy plus `@key` descriptions only (❌ no
  translations; David reviews the copy). Conversational, no "error"/"failed" (`docs/style-guide.md`).
- Index cache freshness: the key covers the first volume only today, and the remote path pays one `get_metadata` per
  `index()` call for it (every listing). Store the parts' `(size, mtime)` with the cached index and revalidate them on a
  hit. Local: stat every part (cheap). Remote: re-checking N parts on every listing is N round-trips per listing, so
  check the first part on the hot path and the rest on the read paths (`open_stream`, `open_sequential_extract`), where
  a stale part would feed wrong bytes; a mismatch drops the entry and re-parses. Document the chosen shape and its
  remote trade-off in the rar `DETAILS.md`.
- Dimmed continuation parts: a name-only predicate in `archive_format.rs` (`is_archive_continuation_name`) for
  `.partN.rar` (N > 1) and `.r00`–`.r99`, mirrored in `archive-paths.ts`, checked against the same shared case list as
  M2's continuation rule. ❌ Don't dim `.sNN` and beyond: `.s19` / `.s28` / `.s37` are Motorola S-record firmware files,
  common in embedded work, and a set past `.r99` (over 101 old-style parts) is rare; those parts still READ fine as
  siblings, they just don't dim. Rows matching it take the existing hidden-row treatment by extending
  `views/full-list-utils.ts::isHiddenRowDimmed` (the ONE place both views ask, `views/DETAILS.md` § "Hidden-entry dim"),
  so `FullList.svelte` and `BriefList.svelte` (both near their size cap) don't change, and its exclusions hold: the
  cursor row, a selected row, and a restricted row render at full strength; a continuation part dims regardless of the
  show-hidden setting otherwise. Screen readers get the description as a parenthesized aside in
  `views/file-row-a11y.ts`'s row name (the WCAG 2.5.3 rule there: added words go in parentheses), for example "(part of
  a multi-part archive)", copy for David to review. Enter behavior per Decision 4.
- The content watch (`src/watch/`) watches the parent DIRECTORY and filters events to the archive file
  (`event_path_targets_archive`), so a rewritten later part refreshes nothing today. Widen the filter to the set's part
  names once the parse knows them, and make sure the refresh actually re-parses (the cache revalidation above covers
  it). Remote parents have no watch (as today).

**Intentions**: open `movie.part1.rar` (or `backup.rar` with `.r00`, `.r01`) on a local disk or an SMB share and see the
whole set's contents; copy out a file that spans parts; get a clear, typed message naming the missing part when one is
gone. In the parent folder, the other parts sit dimmed like Total Commander shows them.

**Landmines**

- **Name generation from the first volume's spelling**: keep its case and its digit width (`part001`), widening only
  when the counter outgrows it; old naming rolls `.r99` → `.s00`. Generate names, ❌ never list the directory and
  pattern-match (a remote listing is expensive, and a directory listing can't be trusted to be complete).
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
(including the missing-part case and a dropped connection while opening a part, which must NOT read as missing), a
changed later part refreshes a watched local pane, a sibling with a wrong volume number → `Corrupt`, a continuation
header that doesn't match its entry → `Corrupt`, a set claiming more than `MAX_VOLUMES` parts → `TooLarge`, a corrupted
packed byte in a middle part fails that part's checksum, the name predicate against the shared case list, Vitests for
`isHiddenRowDimmed` (dimmed, plus cursor/selected/restricted exclusions) and the row's accessible name, the FE
error-message parity tests, and (if the listing surface changed) `desktop-e2e-linux` per the guide. Standard gates (the
whole `cmdr-archive` suite matters here: the cache, `load()`, and the source plumbing change for every format) plus the
`cmdr-operations` copy-error tests.

**As built** (2026-11-29; the rar `DETAILS.md` § "Multi-volume sets" is canonical):

- All eight multi-volume sets list whole and refuse `MissingVolume` without any one later part; 215 entries read
  byte-identical (197 before), 71 archives copy out whole one-pass (64 before). New sets: `cmdr5_volumes_encrypted`
  (`-p`), `cmdr5_volumes_header_encrypted` (`-hp`), `cmdr4_volumes_header_encrypted` (`-hp`, numbered).
  `rar5_multiarchive_solid`'s last member is ARM-filtered, so it refuses `Unsupported` by golden.
- Reality versus the plan: **the sibling opener is the byte source itself**, two defaulted `ArchiveByteSource` methods
  (`sibling`, `modified_nanos`), not a separate trait: the source already travels with every parse and read, so pairing
  needed no signature change and can't be forgotten. **RAR 5 requires a later part's volume number** (every writer
  records it). **Per-part checksums are untweaked**, and only the last part's encryption record carries the tweak flag
  (measured on the fixtures). **`lsar` doesn't follow a header-encrypted RAR 5 set**, so the oracle lists that one with
  `7z` and extracts it with `rar p` (`Expect::listed_by_7z`). Per-part header keys get their own bound by a per-part
  allowance on the key ring. The watch's later-part match is unit-tested on the pure filter plus the cache's names; no
  real-FSEvents cell (those two are capped in `.config/nextest.toml`). Ask Cmdr's live listing says a part is missing (a
  `LiveMiss` of its own) instead of "the volume stopped answering".
- `walk.rs`'s read-ahead moved to `read_ahead.rs` and `volume.rs`'s loading to `volume_load.rs` for the length limit.

**DONE**: every multi-volume fixture lists and extracts per its golden locally and through a remote parent; missing
parts are typed end to end; parts dim in both views; docs updated; branch pushed.

### M6: one-pass batch reads, tar's later duplicate, and unknown-size RAR entries

Added after M5 (David approved raising `cmdr-archive`'s public-surface ceiling for the batch read, since it's a UX win).

**Scope**

- **Compressed tar duplicates** (own commit, red test first): its one-pass and its `open_read` serve the FIRST of two
  same-named members while the tree keeps the later. Match the member the tree kept by its decoded-stream data offset
  (`TarMember::data_offset`, unique per member), ❌ never by name, in both producers.
- **Unknown-size RAR 5 entries** (file flag 0x8) read through the per-file pipe's unknown-length path: listed with no
  size (❌ never a fake `0`), declared `StreamLength::Unknown` with `stored_progress` from the packed bytes, counted by
  `ArchiveIndex::unknown_length_files`, and bounded by `RAR_UNKNOWN_SIZE_OUTPUT_LIMIT` (ratio-based with a floor,
  `TooLarge` past it). Served only as a run of one (non-solid, or a solid group's first member read alone); a solid
  group's later member behind one stays `Unsupported`. RAR 4 has no such flag. The one-pass extract keeps its "every
  member has an exact length" contract: the copy engine's plan pass sends an unknown-size file through the per-file leaf
  (which measures for MTP and WebDAV), and a one-pass request naming one refuses `Unsupported`, ❌ never skips it.
- **A one-pass batch read**: `ArchiveIndex::open_members_extract(roots)`, any mix of files and folders, decoding each
  solid group / folder / stream once in archive order through the existing producers (they already take a wanted set),
  with their early stop and drop-cancel. `open_subtree_extract` becomes its one-root case. On the `Volume` trait,
  `open_sequential_extract` takes the set of paths to extract.
- **The copy engine** (characterize first: pin today's single-folder one-pass route and the per-file route for files):
  its data pass asks the one-pass extract for exactly the files the plan kept, and a selection of several top-level
  FILES in one sequential archive (with or without folders beside them) plans them together and decodes once, through
  the same plan → data split (❌ no forked path). A single file keeps the per-file pipe.
- **Ask Cmdr's `inspect_file`** batches: archive members of one sequential archive read through one pass (stretch; if
  the budget runs out, report what's left).
- A test for Ask Cmdr's missing-part message (M5 left it untested).

**Intentions**: F5 on 20 files in a solid archive decodes the group once; a `rar -si` archive copies out with honest
progress and an honest size; compressed tar agrees with its tree on duplicates.

**Landmines**

- The plan pass and the one-pass request must agree on which files go one-pass: a planned file the producer never
  delivers fails the copy (`first_undelivered`), so the request is built FROM the plan.
- A top-level file's conflict, skip, and rename resolution must stay the same code the per-file route runs (the plan
  pass), or a multi-file F5 behaves differently from a one-file F5.
- An unknown-size stream has no output bound in compcol; the ceiling is ours, checked per chunk.
- `rar5` with `u64::MAX` stops at the FIRST last-block flag, so an unknown size inside a longer run would end the run
  early: that's why it's a run of one only.

**Test plan**: tar duplicate red → green for both routes; unknown-size RAR lists `None`, reads its bytes (stored and
compressed), declares `Unknown` with stored progress, stops `TooLarge` past the ceiling, refuses in a one-pass and
behind a solid group; a `CountingSource` decode count for a multi-file selection (one pass versus N) in `cmdr-archive`
and a copy-engine test that a multi-file F5 opens one extract; characterization tests of the routes before the change;
the missing-part message. Standard gates plus the `cmdr-operations` copy tests touched.

**As built** (2026-11-29; canonical: `crates/cmdr-operations/src/transfer/volume/DETAILS.md` § "One-pass sequential
extract" and the rar `DETAILS.md` § "What reads today"):

- Compressed tar matches members by `TarMember::data_offset` in both routes. 216 RAR entries read byte-identical (215
  before): `patched5_unknown_size`'s `story.txt` now reads, `rar_unknown_size_limit` is 2,048x the packed size with a 4
  GiB floor, and its checksum holds one chunk back so a damaged entry never delivers its end.
- Reality versus the plan: **the multi-file route is not a plan pass over files**. Each selected file still runs as its
  own top-level source (its conflict, Skip, landing, journal row, and outcome unchanged); `SequentialBatch` only changes
  where its first open's bytes come from, and steps aside (per-file read) for a retry, a file the pass went by, or a
  refused pass. Known limit: it asks in selection order, so a selection out of archive order saves less.
- **No ceiling change was needed**: `open_members_extract` is a method on `ArchiveIndex`, and `index-crate-isolation`
  counts root items, modules, and subsystem items, not an existing type's methods. The `Volume` trait's
  `open_sequential_extract` now takes `&[AppPathBuf]` (`cmdr-fs`).
- Decode counts (`solid_test.rs::a_batch_of_solid_files_decodes_their_group_once_where_single_reads_repeat_its_prefix`):
  six files of `cmdr5_solid` decode their group once as a batch, once per member read alone.
- Left: routing Ask Cmdr's `inspect_file` batches through `open_sequential_extract` (it runs each path on its own
  blocking thread under a per-path deadline, so a shared pass needs its runner reshaped), and sorting a batched
  selection into archive order.

**DONE**: the items above landed with their tests (or the stretch reported as left); docs updated; branch pushed.

### Close-out (lead, after M5)

Per the guide: fresh-eyes review rounds on THIS plan before M1; after M5, an adversarial conformance review against the
invariants below, a docs-audit agent over all commit bodies and touched `CLAUDE.md`s, `pnpm check --only-slow`
(backgrounded, once), strip milestone tags, land as one batch, then update issue #726 (answer its two open questions:
pure-Rust compcol, no UnRAR; first volume browsable, others dimmed) and file follow-ups: SFX `.exe`, Enter-jumps-to-
first-volume if Decision 4 was (a), the RAR3 streaming upstream PR if Decision 1 was (a), any perf follow-up, the
ARM-filter gap upstream, routing `inspect_file`'s batches through the one-pass extractor and sorting a batched selection
into archive order (both left by M6).

## Biggest risks

1. **compcol maturity**: two months old, 14 stars, breaking changes in minors. A decoder bug yields wrong bytes, which
   CRC catches but users see as "damaged". Mitigation: the goldens, differential checks against `unar`, the seam in
   `decode.rs`, the fuzz targets, and pinning the minor version. Fallback if it disappoints: rarchive (MIT, broader RAR
   coverage incl. ARM, claims faster than UnRAR) is the obvious second source; ❌ not without David's call.
2. **RAR3 whole-member buffering** (Decision 1).
3. **Throughput**: compcol's rar5 moves bytes one at a time through `VecDeque`s; unknown until M3b measures it.
4. **RAR4 crypto quirks** (SHA-1 variant, byte order), bounded by the stretch rule in M4.
5. **Hand-written parsers of hostile input**: mitigated by the libarchive hostile corpus, checked arithmetic, caps, and
   fuzzing from M2 on.
6. **Remote multi-volume and many-small-files archives**: round-trips; mitigated by the walk driver's read-ahead (M2; ❌
   not a source decorator).

## Invariants register (the conformance review checks every one)

1. No RAR write path exists; `ArchiveFormat::Rar` is refused by `ensure_zip_writable` by type.
2. No UnRAR-derived code; every ported snippet has an attribution header and a `third-party-vendored.json` credit.
3. Every RAR entry name entering the tree passed `sanitize_entry_name`; extraction matches sanitized names only; a
   redirection target is never joined onto a path.
4. The parser does no I/O of its own; all bytes arrive through `ArchiveByteSource` (local or the parent's `read_range`),
   and sibling volumes open through the parent for a remote parent.
5. Every header-sized allocation is capped and fails `TooLarge` before allocating: header size, entry count
   (`MAX_TREE_NODES`), dictionary window, RAR3 buffered input, KDF iterations and distinct derivations, and volume
   count; an unknown-size entry's output is capped (`rar_unknown_size_limit`, `TooLarge` past it) and it reads only
   alone (`Unsupported` inside a longer run or a one-pass extract). The one documented exception is compcol's
   bitstream-sized PPMd model (≤ ~256 MiB).
6. No compcol type or error escapes `rar/decode.rs`; every current `compcol::Error` variant is named there and the
   `#[non_exhaustive]` `_` arm maps to `Corrupt`.
7. Every extracted entry is integrity-checked (CRC32, tweaked CRC, or BLAKE2sp); a mismatch or decoder failure is
   `Corrupt`, or `WrongPassword` when an encrypted entry had a supplied password.
8. `Encrypted` only for a cipher we can decrypt; every other cipher is `Unsupported`. No classification by message text
   anywhere.
9. RAR 7's large-dictionary algorithm (version 1 without bit 0x100000) and RAR 1.5 are refused as `Unsupported` by name.
10. Decoding and key derivation run on the passed runtime's blocking pool, stream in `CHUNK_SIZE` chunks through the
    bounded channel, and stop when the reader drops, including while discarding a solid prefix (which sends nothing).
11. Links never write and never chain: symlinks, Windows symlinks, and junctions extract to nothing; a hardlink or file
    copy reads an earlier regular file's bytes, found by sanitized name.
12. `archive_format.rs` and `archive-paths.ts` agree on every suffix, the continuation rule, and writability (parity
    tests).
13. Continuation parts are never browsable archives and render dimmed (through `isHiddenRowDimmed`, so the cursor,
    selected, and restricted rows stay full strength), with the aside in their accessible name.
14. A missing volume is the typed `MissingVolume` end to end (listing reason and copy error), naming the part.
15. The one-pass extract delivers every wanted member, the one the tree kept for a duplicated name, or fails typed; the
    copy engine's data pass fails rather than report success with planned files missing.
16. Docs describe the current state: `src/read/rar/CLAUDE.md` + `DETAILS.md` exist and are linked; `src/read/CLAUDE.md`,
    `src/read/DETAILS.md`, `crates/cmdr-archive/CLAUDE.md`, and `docs/architecture.md` name RAR; no milestone tags in
    code or docs.
