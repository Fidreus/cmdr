# RAR reading: details

The reader itself arrives milestone by milestone (`docs/specs/rar-read-plan.md`). What exists today is the ground truth
it's tested against.

## Fixtures

All in `crates/cmdr-archive/test-fixtures/rar/`: 111 archive files forming 97 sets (about 600 KB; each file under 64
KiB). Fixtures never ship, so their license texts sit beside them in `LICENSES/` instead of in the shipped notices.
`.gitattributes` there turns off line-ending conversion, since the goldens hash the bytes.

### Goldens

One `<first volume minus .rar>.expected.json` per set (`cmdr5_volumes.part1.expected.json` for `cmdr5_volumes.part1.rar`
and its parts). Keys are sorted; entries are in archive order.

- `format`: `rar5` or `rar4`, from the signature.
- `error`: an `ArchiveError` variant the whole archive must fail with. Present instead of `entries`.
- `password`: the one to open with, as the user types it (the 148-character one included; RAR uses its first 127).
- `volumes`: every part's file name, for a multi-volume set only.
- `entries[]`: one per stored header, duplicates included.
  - `path`: the raw stored name as `lsar` decodes it (RAR4 `\` already shown as `/`), BEFORE `sanitize_entry_name`.
  - `is_dir`, `is_symlink` (RAR5 redirection types 1–3, or a RAR4 Unix symlink), `encrypted`.
  - `size`: the unpacked size (absent for directories, `null` when the header says it's unknown).
  - `mtime`: Unix seconds. DOS times (RAR4) are read as UTC wall clock: the RAR4 fixtures were made with `TZ=UTC`, so
    the value equals the file's real time. RAR4's extended-time record (the odd second) comes from `7z`, which reads it,
    where `lsar` drops it.
  - `mode`: the low nine bits, only for a Unix host (RAR5 OS 1, RAR4 OS 3), as a decimal number (`420` = `0o644`).
  - `symlink_target` / `hardlink_target`: informational; a hardlink or file copy (RAR5 types 4–5) lists as a file.
  - `sha256`: the content, when an oracle could extract it; a hardlink carries its earlier target's.
  - `error`: the `ArchiveError` variant reading this entry must fail with. It can sit beside `sha256` when an oracle
    reads what Cmdr refuses by design (`rar5_arm`'s ARM filter).

### The oracle

`src/read/rar/oracle_test.rs`. Regenerate with `cargo nextest run -p cmdr-archive rar_oracle --run-ignored all` (~30 s);
it rewrites the patched fixtures, then every golden, and a second run leaves the tree unchanged.

- Listing: `lsar -json`. Content: `unar -o - -i N` after `lsar -t -i N` confirms the checksum (`unar` alone exits 0 on a
  bad CRC). Where `unar` fails, RARLAB's `rar p` (the reference) supplies the content, and that's recorded as a gap.
- Cross-checks, each a "gap" when it disagrees: `rar p` on every member with known content, `7z l -slt` entry for entry
  (paths, dir flags, sizes, times) plus `7z x` of STORED members (Homebrew's p7zip ships without its RAR codec),
  `bsdtar -t` and `-x` (skipped for encrypted and multi-volume sets, which libarchive can't read by design), and
  rar-codec's `.expected` bodies.
- Tools run with `TZ=UTC`, no stdin, and a 10 s cap each (`bsdtar` spins forever on `rar5_dirdata`).
- Passwords reach the tools truncated to 127 characters: `lsar`, `unar`, and `7z` don't truncate.
- The curated part lives in `oracle_expectations.rs`: passwords, archive-level and entry-level errors (each with its
  reason), and `KNOWN_GAPS` (fixture, tool, why). An unlisted gap fails the run, and so does a listed one that closed.
- `rar_goldens_cover_every_fixture` always runs: one golden per set and no orphan volumes, valid error kinds, every
  `patched*.rar` byte-equal to its recipe's output, and no expectation or gap naming a missing fixture.

Tools (verified 2026-11-28 on macOS arm64): `lsar`/`unar` 1.10.7 and `7z` (p7zip 17.05) from `/opt/homebrew/bin`,
`bsdtar` 3.5.3 (libarchive 3.7.4) from the system, and RARLAB's trial `rar` 7.23 in `~/.local/bin` (from
`rarmacos-arm-723.tar.gz`). RAR 7 can't WRITE RAR4 any more (`-ma4` is gone), so the RAR4 fixtures were made with `rar`
6.24 (`rarmacos-arm-624.tar.gz`, installed as `~/.local/bin/rar6`). The trial CLIs only make test data.

### Findings the goldens encode

- Four libarchive "decoder" fixtures (`rar5_distance_overflow`, `_invalid_dict_reference`, `_leftshift1`, `_leftshift2`)
  and `_truncated_huff` start with a header of size 0, and `_different_window_size`, `_different_solid_window_size`, and
  `_dirdata` have a broken main header (`rar t`: "Corrupt header is found"). A strict parser refuses them at open, so
  they never reach the decoder; the fuzz targets cover that ground.
- `rar5_bad_tables` is VALID: RARLAB's `rar` extracts it with a good CRC, while libarchive and `unar` reject it.
- RAR requires the main header right after the signature (after the encryption header in a header-encrypted RAR5).
  libarchive tolerates its absence; the goldens don't (`rar5_redir_overflow`, `rar_endarc_huge`, `rar_newsub_huge`,
  `rar_symlink_huge`, `rar_ppmd_use_after_free{,2}`).
- libarchive's `rar4_encrypted` and `rar5_encrypted` give `d.txt` a password of its own: `WrongPassword` for that member
  only.
- `rar5_extra_field_version` stores `bin/2to3` twice (one with a file-version record); libarchive and 7z show the
  versioned one as `bin/2to3;1` / `[VER]/1/bin/2to3`. The golden keeps the stored name twice (later wins).
- `unar` gets a 127-character RAR4 password wrong (`cmdr4_password_over_127`); `rar` takes the full 148 characters and
  refuses the first 126, so truncation at 127 is real for both formats.
- libarchive and p7zip show `rar_unicode`'s names in NFD on macOS; `rar` and `lsar` show the stored NFC.

### Provenance

libarchive (BSD-2, `LICENSES/libarchive-COPYING`), commit `0f88440faf2fd20894ff35de1eeb7e52b3ebcd95`, each
`libarchive/test/test_read_format_<name>.uu` uudecoded to `<name>`:

- RAR4: `rar.rar`, `rar_unicode`, `rar_windows`, `rar_compress_normal`, `rar_compress_best`, `rar_multi_lzss_blocks`,
  `rar_encryption_data` / `_header` / `_partially` (password `12345678`), `rar4_encrypted`, `rar4_encrypted_filenames`,
  `rar4_solid_encrypted` (password `password`), `rar_subblock`, `rar_noeof`, `rar_multivolume.part0001`–`0004`, and the
  hostile `rar_invalid1`, `rar_endarc_huge`, `rar_newsub_huge`, `rar_symlink_huge`, `rar_ppmd_use_after_free{,2}`.
  `rar_filter.rar` (94 KB) stays out; `cmdr4_x86` covers RAR4's VM filter instead.
- RAR5: `rar5_stored`, `_compressed`, `_multiple_files`, `_multiple_files_solid`, `_solid`, `_unicode`, `_win32`,
  `_symlink`, `_hardlink`, `_blake2`, `_fileattr`, `_owner`, `_extra_field_version`, `_solid_window_grow`,
  `_solid_window_shrink`, `_arm`, `_encrypted`, `_encrypted_filenames`, `_solid_encrypted` (password `password`),
  `_multiarchive_solid.part01`–`04`, and the hostile `_bad_tables` (valid after all, see above), `_distance_overflow`,
  `_extra_field_underflow`, `_redir_overflow`, `_truncated_huff`, `_unpacked_size_exceeds_declared`,
  `_window_buf_and_size_desync`, `_bytes_remaining_underflow`, `_invalid_dict_reference`, `_leftshift1`, `_leftshift2`,
  `_owner_name_toolong`, `_group_name_toolong`, `_different_window_size`, `_different_solid_window_size`, `_dirdata`.

rar-codec in rgx (Apache-2.0, `LICENSES/rgx-LICENSE-APACHE` and `rgx-NOTICE-excerpt.txt`), commit
`aa3809a746c2407d88d61c040b6e3a0ea5011da4`, `crates/rar-codec/testdata/rar/`: `rar5-mv.part01`–`05.rar` as
`rgx5_mv.part01`–`05.rar` (made by RARLAB `Rar.exe` 7.20, `a -ma5 -m3 -v1k -ep1`), and `rar5-note.expected` /
`rar5-body.expected` as `rgx5_mv.note.expected` / `rgx5_mv.body.expected`.

Made for Cmdr (`cmdr5_*` by `rar` 7.23, `cmdr4_*` by `rar` 6.24), every command run as
`rar a -idq -m3 <switches> <archive> <files>` from the input folder with `TZ=UTC`. Inputs are fake: short `test_user_1`
text files (`notes.txt`, `hidden.txt`, `docs/*.txt`, a 0-byte `empty.txt`, an `empty_dir/`, a `0o755` `run.sh`,
`precise.txt` with a nanosecond mtime), all at 2024-01-02 03:04:05 local (02:04:05 UTC), plus three seeded-generator
outputs: `story.txt` (16 KB of English-like text), `test_program.bin` (100 KB of x86-like code dense in E8 calls), and
`spanning.bin` (50,000 random bytes). Extract an archive to get its input back.

- `cmdr5_basic`: `-ma5 -m0`, `notes.txt docs empty.txt empty_dir run.sh precise.txt`.
- `cmdr5_compressed`: `-ma5`, `story.txt notes.txt`.
- `cmdr5_solid`: `-ma5 -s`; `cmdr5_solid_groups`: `-ma5 -s=2f` (a new group every two files); both
  `docs story.txt notes.txt`.
- `cmdr5_encrypted`: `-ma5 -ptest_password_1`, `notes.txt hidden.txt story.txt`.
- `cmdr5_header_encrypted`: `-ma5 -hptest_password_1`, `notes.txt hidden.txt`.
- `cmdr5_long_password`: `-ma5 -ptest_password_1_long_enough_for_sha1`; `cmdr5_password_over_127`:
  `-ma5 -p<the 148-character password>` (`rar` warns it truncates); both `notes.txt`.
- `cmdr5_blake2_stored`: `-ma5 -m0 -htb`, `notes.txt docs`; `cmdr5_blake2`: `-ma5 -htb`, `story.txt`.
- `cmdr5_quick_open`: `-ma5 -qo+`, `notes.txt docs`. `cmdr5_comment`: `-ma5 -z<comment file>`, `notes.txt`.
  `cmdr5_recovery`: `-ma5 -rr`, `notes.txt story.txt`.
- `cmdr5_volumes.part1`–`3`: `-ma5 -m0 -v20k`, `notes.txt spanning.bin hidden.txt` (`spanning.bin` spans all three).
- `cmdr5_x86`: `-ma5 -md8m -mce+`, `test_program.bin` (x86 filter forced, 8 MB dictionary).
- `cmdr5_links`: `-ma5 -m0 -oh -ol`, `links/aaaa.txt links/hard.txt links/zzzz.txt links/syml.txt` (`hard.txt` a
  hardlink of `aaaa.txt`, `syml.txt` a symlink to it).
- `cmdr5_names`: `-ma5 -m0`, `abcevil.txt dups/one.txt dups/two.txt` (the base for the name patches).
- `cmdr4_stored`: `-ma4 -m0`, `notes.txt docs empty.txt empty_dir run.sh`.
- `cmdr4_normal`: `-ma4`, `story.txt notes.txt`. `cmdr4_ppmd`: `-ma4 -m5 -mct+` (PPMd forced; `-m5` alone picks LZ),
  `story.txt`. `cmdr4_solid`: `-ma4 -s`, `docs story.txt notes.txt`.
- `cmdr4_encrypted`, `cmdr4_header_encrypted`, `cmdr4_long_password`, `cmdr4_password_over_127`: as their RAR5 twins,
  with `-ma4`.
- `cmdr4_old_volumes.rar` / `.r00` / `.r01`: `-ma4 -m0 -vn -v20k`, `notes.txt spanning.bin hidden.txt`.
- `cmdr4_x86`: `-ma4 -mce+`, `test_program.bin` (RAR4's E8 VM filter). `cmdr4_names`: `-ma4 -m0`, `abcevil.txt`.

Hand-patched (`patched*.rar`), each derived by a recipe in `fixture_patches.rs` that fixes the header CRC:
`patched5_dotdot` and `patched4_dotdot` (`../evil.txt`, `..\evil.txt`), `patched5_duplicate` (`dups/two.txt` renamed to
`dups/one.txt`), `patched5_hardlink_later` / `_to_symlink` / `_self`, `patched5_unknown_size` (file flag 0x8; its
content is `cmdr5_compressed`'s `story.txt`), `patched5_lg2_count_25`, `patched5_dict_8g_v1` (RAR 7's version-1
algorithm with an 8 GiB dictionary: `rar` shrinks the dictionary to fit small input, so only a patch makes one),
`patched5_dict_2g` (a 2 GiB version-0 dictionary on tiny content), and `patched4_unp_ver_15` (RAR 1.5 data).

Adding a fixture: drop it in (or add a recipe), add an expectation if it needs a password or must fail, regenerate, and
list it here.
