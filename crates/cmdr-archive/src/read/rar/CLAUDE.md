# RAR reading

Read-only RAR support (issue #726): our own sans-IO container parser, the shared tree on top, and per-entry reads. Lists
RAR 5 and reads its STORED entries today; RAR 4 refuses `Unsupported("RAR 4")`.

## Module map

- `vint.rs` + `v5.rs`: RAR 5 headers from byte slices, no I/O. `walk.rs`: the header walk through `ArchiveByteSource`,
  with its read-ahead, producing version-neutral `entry.rs` entries. `read.rs`: what a read can serve, the stored
  reader, the one-pass producer. `checksum.rs`: CRC32 and BLAKE2sp. `mod.rs`: `RarStore`, the `EntryStore::Rar` arm.
- Tests: `golden_test.rs` (every fixture against its golden), `hostile_test.rs` (caps, refusals, fetch counts, built by
  `test_builder.rs`), `v5_test.rs`. The oracle that writes the goldens: `oracle_test.rs`, `oracle_expectations.rs`,
  `fixture_patches.rs`; shared loaders in `golden.rs`.

## Must-knows

- **Read only, forever. ❌ Never read, copy, or paraphrase RARLAB UnRAR source** (nor the `unrar` crate, nor 7-Zip's
  `Rar*` decoders). Allowed references: the technote, libarchive, rar-codec, rarchive, with attribution.
- **The parser does no I/O**: `v5.rs` answers "parsed" or "need N bytes"; only `walk.rs` reads. ❌ No `std::fs`.
- **Read-ahead lives in the walk, ❌ never as a decorator on the volume's source**: that source also serves every entry
  read, so a forward cache there re-buffers entry data.
- **Every size is attacker-chosen**: checked against what's left of its header before use; 64-bit offset math is
  `checked_add`. A refusal is typed: `Corrupt` for a lie, `TooLarge` past a cap, `Unsupported` for what we can't serve.
- **Header encryption is `Unsupported`, ❌ never `Encrypted`** until it decrypts: `Encrypted` opens a password prompt
  whose answer would loop straight back to it.
- **Reads refuse up front** (`read::plan`): a one-pass extract plans every wanted member before sending one, and ❌
  never skips a member it can't serve.
- **Links never chain**: a hard link resolves at parse to an EARLIER regular file's entry index, else `Corrupt`.
- **Tests compare against the goldens, never the tools.** ❌ Never hand-edit a golden or a `patched*.rar`: change the
  expectation or the recipe and regenerate. A golden's `path` is the RAW stored name.

Format notes, what reads today, the read-ahead, the fixtures, the oracle, and the provenance list: `DETAILS.md`.
