# RAR reading

Read-only RAR support (issue #726): our own sans-IO container parser, the shared tree on top, and per-entry reads. Lists
RAR 5 and RAR 4 and reads their stored and compressed entries, solid groups, encryption, and multi-volume sets included.

## Module map

- `vint.rs` + `v5.rs` (RAR 5 headers) and `v4.rs` (RAR 4 blocks): byte slices in, no I/O. `walk.rs`: the header walk
  through `ArchiveByteSource`, every part of a set, producing version-neutral `entry.rs` entries; `read_ahead.rs` its
  window. `volumes.rs`: part names, and a read's view of the parts. `read.rs`: what a read can serve, the reader, the
  one-pass producer; `packed.rs` an entry's packed bytes across parts, decrypted. `decode.rs`: the ONLY `compcol`
  importer (decoder choice, window sizing, caps, error mapping). `crypto.rs`: the two KDFs, AES-CBC, tweaked checksums.
  `checksum.rs`: CRC32 and BLAKE2sp. `mod.rs`: `RarStore`, the `EntryStore::Rar` arm.
- Tests: `golden_test.rs` (every fixture against its golden), `hostile_test.rs` + `hostile_v4_test.rs` (caps, refusals,
  fetch counts, built by `test_builder.rs`), `decode_test.rs` (feeding, damage, decoder caps), `solid_test.rs` (solid
  runs, decode-once, cancel mid-prefix), `crypto_test.rs` + `encrypted_test.rs`, `volumes_test.rs` (a part gone,
  damaged, swapped, or foreign), `v5_test.rs`, `v4_test.rs`. The oracle that writes the goldens: `oracle_test.rs`,
  `oracle_expectations.rs`, `fixture_patches.rs`; shared loaders in `golden.rs`.

## Must-knows

- **Read only, forever. ❌ Never read, copy, or paraphrase RARLAB UnRAR source** (nor the `unrar` crate, nor 7-Zip's
  `Rar*` decoders). Allowed references: the technote, libarchive, rar-codec, rarchive, with attribution.
- **The parser does no I/O**: `v5.rs` and `v4.rs` answer "parsed" or "need N bytes"; only `walk.rs` reads. ❌ No
  `std::fs`.
- **Read-ahead lives in the walk, ❌ never a decorator on the source**, which also serves entry reads.
- **Every size is attacker-chosen**: checked against what's left of its header before use; 64-bit offset math is
  `checked_add`. A refusal is typed: `Corrupt` for a lie, `TooLarge` past a cap, `Unsupported` for what we can't serve.
- **`Encrypted` only for a cipher we decrypt**: it opens the password prompt, so RAR 2.0's cipher, an unknown RAR 5
  version, and a KDF over the cap refuse `Unsupported` / `TooLarge` first, with or without a password.
- **A decode or checksum failure is the password's fault unless a check value proved it** (`read::blame_the_password`,
  `walk::first_decrypted`). ❌ Never log a password, salt, or key; keys live in `Zeroizing`.
- **compcol stays behind `decode.rs`**: no compcol type or error leaves it, every current `compcol::Error` variant is
  named there, and anything a header sizes (the RAR 5 window, RAR 4's buffered input) is capped `TooLarge` before the
  decoder exists. Re-read compcol's `Error` and memory notes on every bump.
- **Reads refuse up front** (`read::plan`): a one-pass extract plans every wanted member before sending one, and ❌
  never skips a member it can't serve.
- **Links never chain**: a hard link resolves at parse to an EARLIER regular file's entry index, else `Corrupt`.
- **A set's later parts are named from the first part's file name** (❌ never from inside the archive, ❌ never a folder
  listing) and opened through `ArchiveByteSource::sibling`; ❌ no part's source in the index. Missing: `MissingVolume`.
  Only the LAST part's checksums are the file's.
- **RAR 4 DOS times are the writer's wall clock**: `parse` reads them in the system zone, tests through `parse_in` with
  a fixed one (the goldens record UTC).
- **Tests compare against the goldens, never the tools.** ❌ Never hand-edit a golden or a `patched*.rar`: change the
  expectation or the recipe and regenerate. A golden's `path` is the RAW stored name.

Format notes, what reads today, decoding, sets, the fixtures, the oracle, and provenance: `DETAILS.md`.
