//! The curated half of the RAR goldens: what Cmdr must do where the oracles can't
//! say it (passwords, deliberately broken fixtures, refusals by design), and the
//! known gaps between the oracles. Everything else in a golden is mechanical oracle
//! output (`oracle_test.rs`).
//!
//! The `_test_support` name keeps it out of CodeQL (`.github/codeql/codeql-config.yml`
//! ignores test files by name, and `#[cfg(test)]` alone doesn't), where its fixture
//! passwords read as `rust/hard-coded-cryptographic-value` alerts.

/// A fixture's non-default expectation, keyed by its first volume's file name.
pub(super) struct Expect {
    pub fixture: &'static str,
    pub password: Option<&'static str>,
    /// The whole archive fails to open with this `ArchiveError` variant.
    pub open_error: Option<&'static str>,
    /// `(entry path, ArchiveError variant)`: the listing works, reading this entry fails.
    pub entry_errors: &'static [(&'static str, &'static str)],
    /// `lsar` can't list it whole (it doesn't follow a header-encrypted RAR 5
    /// set past its first part), so the listing comes from `7z l -slt` and the
    /// content from RARLAB's `rar p`.
    pub listed_by_7z: bool,
}

const NONE: Expect = Expect {
    fixture: "",
    password: None,
    open_error: None,
    entry_errors: &[],
    listed_by_7z: false,
};

const fn pw(fixture: &'static str, password: &'static str) -> Expect {
    Expect {
        fixture,
        password: Some(password),
        ..NONE
    }
}

const fn corrupt(fixture: &'static str) -> Expect {
    Expect {
        fixture,
        open_error: Some("Corrupt"),
        ..NONE
    }
}

const fn entry(fixture: &'static str, entry_errors: &'static [(&'static str, &'static str)]) -> Expect {
    Expect {
        fixture,
        entry_errors,
        ..NONE
    }
}

/// The 148-character password (`test_password_1_` nine times, then `x140`). Both
/// formats use only its first 127 characters, which `rar` itself warns about; `rar`
/// accepts the full one and refuses the first 126.
pub(super) const PASSWORD_OVER_127: &str = "test_password_1_test_password_1_test_password_1_test_password_1_test_password_1_\
test_password_1_test_password_1_test_password_1_test_password_1_x140";

pub(super) const EXPECTATIONS: &[Expect] = &[
    // Passwords: libarchive's (found by trying the usual ones with `rar t`) and ours.
    pw("rar_encryption_data.rar", "12345678"),
    pw("rar_encryption_header.rar", "12345678"),
    pw("rar_encryption_partially.rar", "12345678"),
    pw("rar4_encrypted_filenames.rar", "password"),
    pw("rar4_solid_encrypted.rar", "password"),
    pw("rar5_encrypted_filenames.rar", "password"),
    pw("rar5_solid_encrypted.rar", "password"),
    pw("cmdr5_encrypted.rar", "test_password_1"),
    pw("cmdr5_header_encrypted.rar", "test_password_1"),
    pw("cmdr4_encrypted.rar", "test_password_1"),
    pw("cmdr4_header_encrypted.rar", "test_password_1"),
    pw("cmdr5_long_password.rar", "test_password_1_long_enough_for_sha1"),
    pw("cmdr4_long_password.rar", "test_password_1_long_enough_for_sha1"),
    pw("cmdr5_password_over_127.rar", PASSWORD_OVER_127),
    pw("patched5_no_check.rar", "test_password_1"),
    pw("cmdr4_password_over_127.rar", PASSWORD_OVER_127),
    pw("cmdr5_volumes_encrypted.part1.rar", "test_password_1"),
    Expect {
        fixture: "cmdr5_volumes_header_encrypted.part1.rar",
        password: Some("test_password_1"),
        listed_by_7z: true,
        ..NONE
    },
    pw("cmdr4_volumes_header_encrypted.part1.rar", "test_password_1"),
    // libarchive's `d.txt` has a password of its own (RAR allows one per file): with
    // the archive's, that one member is `WrongPassword`.
    Expect {
        fixture: "rar4_encrypted.rar",
        password: Some("password"),
        entry_errors: &[("d.txt", "WrongPassword")],
        ..NONE
    },
    Expect {
        fixture: "rar5_encrypted.rar",
        password: Some("password"),
        entry_errors: &[("d.txt", "WrongPassword")],
        ..NONE
    },
    // A KDF exponent over the cap of 24 refuses before deriving anything.
    Expect {
        fixture: "patched5_lg2_count_25.rar",
        password: Some("test_password_1"),
        entry_errors: &[
            ("notes.txt", "TooLarge"),
            ("hidden.txt", "TooLarge"),
            ("story.txt", "TooLarge"),
        ],
        ..NONE
    },
    // Header size 0: the header can't even hold its type (libarchive reads past it).
    corrupt("rar5_distance_overflow.rar"),
    corrupt("rar5_invalid_dict_reference.rar"),
    corrupt("rar5_leftshift1.rar"),
    corrupt("rar5_leftshift2.rar"),
    corrupt("rar5_truncated_huff.rar"),
    // Despite their names, invalid samples too (libarchive's tests only check for no
    // crash, and RARLAB's `rar t` says "Main archive header is corrupt"): a main
    // header of size 0, or one whose extra area is as long as the whole header.
    corrupt("rar5_different_window_size.rar"),
    corrupt("rar5_different_solid_window_size.rar"),
    corrupt("rar5_dirdata.rar"),
    // An extra area or a record overrunning its header (libarchive: FATAL at the header).
    corrupt("rar5_extra_field_underflow.rar"),
    corrupt("rar5_unpacked_size_exceeds_declared.rar"),
    corrupt("rar5_owner_name_toolong.rar"),
    corrupt("rar5_group_name_toolong.rar"),
    // No main header before the first file header, then a header running past EOF.
    corrupt("rar5_redir_overflow.rar"),
    // Header CRC mismatches from the first file header on.
    corrupt("rar5_window_buf_and_size_desync.rar"),
    // The header after the first file runs past EOF.
    corrupt("rar5_bytes_remaining_underflow.rar"),
    // RAR4 blocks with no main header after the marker (and huge sizes after that).
    corrupt("rar_endarc_huge.rar"),
    corrupt("rar_newsub_huge.rar"),
    corrupt("rar_symlink_huge.rar"),
    corrupt("rar_ppmd_use_after_free.rar"),
    corrupt("rar_ppmd_use_after_free2.rar"),
    // Valid headers, broken compressed data: `rar t` reports a checksum error.
    entry("rar_invalid1.rar", &[("test", "Corrupt")]),
    // compcol has no ARM filter yet; `unar` and `rar` decode it, so the golden keeps
    // its SHA-256 for the day it does.
    entry("rar5_arm.rar", &[("elf-Linux-ARMv7-ls", "Unsupported")]),
    // The same ARM binary, the last member of a solid group spread over four parts.
    entry(
        "rar5_multiarchive_solid.part01.rar",
        &[("elf-Linux-ARMv7-ls", "Unsupported")],
    ),
    // Its block's bit-length table is oversubscribed (twenty 1-bit codes) and its main
    // table empty. RARLAB's `rar` decodes it anyway; compcol, libarchive, and `unar`
    // refuse such tables, and so do we. The golden keeps `rar`'s SHA-256.
    entry("rar5_bad_tables.rar", &[("bad_tables.txt", "Corrupt")]),
    // A hardlink must point at an EARLIER regular file.
    entry("patched5_hardlink_later.rar", &[("links/hard.txt", "Corrupt")]),
    entry("patched5_hardlink_to_symlink.rar", &[("links/hard.txt", "Corrupt")]),
    entry("patched5_hardlink_self.rar", &[("links/hard.txt", "Corrupt")]),
    // Refused by name: RAR 7's large-dictionary algorithm, and RAR 1.5 data. The 8 GiB
    // one's data is really version 0, so `unar` (which ignores the version) decodes it.
    entry("patched5_dict_8g_v1.rar", &[("story.txt", "Unsupported")]),
    entry("patched4_unp_ver_15.rar", &[("story.txt", "Unsupported")]),
];

/// A cross-check oracle that disagrees with the golden on a fixture, or can't read
/// it, for a known reason. The oracle test fails on any gap not listed here AND on a
/// listed gap that has closed, so this list stays exact.
pub(super) struct Gap {
    pub fixture: &'static str,
    pub tool: &'static str,
    pub why: &'static str,
}

const fn gap(fixture: &'static str, tool: &'static str, why: &'static str) -> Gap {
    Gap { fixture, tool, why }
}

const NFD: &str = "libarchive and p7zip turn names into NFD on macOS; rar and lsar keep the stored NFC";
const VERSIONED: &str =
    "it lists the file-version record as a second name (`;1`, `[VER]/1/`); lsar and rar list the stored name twice";
const OLD_7Z: &str = "p7zip 17.05 can't list it";

/// Checked with lsar/unar 1.10.7, RARLAB rar 7.23, p7zip 17.05, and bsdtar 3.5.3
/// (libarchive 3.7.4) on macOS, 2026-11-28.
pub(super) const KNOWN_GAPS: &[Gap] = &[
    gap(
        "cmdr4_password_over_127.rar",
        "unar",
        "unar's RAR4 key derivation fails on a 127-character password",
    ),
    gap(
        "cmdr5_volumes_header_encrypted.part1.rar",
        "unar",
        "lsar and unar don't follow a header-encrypted RAR 5 set past its first part, so 7z lists it and rar extracts it",
    ),
    gap(
        "cmdr4_solid.rar",
        "bsdtar",
        "libarchive 3.7.4: \"RAR solid archive support unavailable\"",
    ),
    gap(
        "patched5_dict_2g.rar",
        "bsdtar",
        "libarchive 3.7.4: \"Declared dictionary size is not supported\"",
    ),
    gap(
        "patched5_dict_8g_v1.rar",
        "rar",
        "rar refuses a dictionary over 4 GB unless allowed with -md/-mdx",
    ),
    gap(
        "patched5_no_check.rar",
        "unar",
        "unar treats a zeroed password check as a wrong password; rar skips it and extracts with good CRCs",
    ),
    gap(
        "patched5_unknown_size.rar",
        "bsdtar",
        "libarchive: \"Files with unknown unpacked size are not supported\"",
    ),
    gap(
        "patched5_unknown_size.rar",
        "unar",
        "unar can't extract an entry of unknown size; rar does",
    ),
    gap("rar5_bad_tables.rar", "7z", OLD_7Z),
    gap(
        "rar5_bad_tables.rar",
        "bsdtar",
        "libarchive rejects its Huffman tables; rar extracts it with a good CRC",
    ),
    gap(
        "rar5_bad_tables.rar",
        "unar",
        "unar rejects its Huffman tables; rar extracts it with a good CRC",
    ),
    gap("rar5_extra_field_version.rar", "7z", VERSIONED),
    gap("rar5_extra_field_version.rar", "bsdtar", VERSIONED),
    gap("rar5_solid_window_grow.rar", "7z", OLD_7Z),
    gap(
        "rar5_solid_window_grow.rar",
        "unar",
        "unar fails both members; rar extracts them with good CRCs",
    ),
    gap(
        "rar5_solid_window_shrink.rar",
        "bsdtar",
        "libarchive 3.7.4 fails b.txt (the window-shrink bug the fixture pins)",
    ),
    gap("rar_invalid1.rar", "7z", OLD_7Z),
    gap("rar_invalid1.rar", "bsdtar", "libarchive 3.7.4 refuses to list it"),
    gap("rar_unicode.rar", "7z", NFD),
    gap("rar_unicode.rar", "bsdtar", NFD),
];
