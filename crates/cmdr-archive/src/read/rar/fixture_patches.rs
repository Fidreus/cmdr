//! Recipes for the hand-patched hostile RAR fixtures: each one derives a checked-in
//! `patched*.rar` from a checked-in base archive, byte for byte, so the patch is
//! reviewable code and can't drift from the bytes (`rar_goldens_cover_every_fixture`
//! re-derives every one).
//!
//! A RAR header CRC covers the name and every field, so a patch without the CRC fix
//! only ever tests `Corrupt`. Every edit here goes through [`rar5_rewrite_header`] or
//! [`rar4_fix_crc`], which recompute it. The walkers below only understand the
//! well-formed archives our own `rar` CLI wrote; they panic on anything else.

use std::ops::Range;

/// One derived fixture: `output` is `apply(base bytes)`.
pub(super) struct Patch {
    pub output: &'static str,
    pub base: &'static str,
    pub apply: fn(&mut Vec<u8>),
}

pub(super) const PATCHES: &[Patch] = &[
    // A name that climbs out of the extraction root (RAR5 separators are `/`).
    Patch {
        output: "patched5_dotdot.rar",
        base: "cmdr5_names.rar",
        apply: |b| rar5_rename(b, "abcevil.txt", "../evil.txt"),
    },
    // Two entries with the same name and different content: the later one must win.
    Patch {
        output: "patched5_duplicate.rar",
        base: "cmdr5_names.rar",
        apply: |b| rar5_rename(b, "dups/two.txt", "dups/one.txt"),
    },
    // Hardlinks whose target is a LATER file, a symlink, and the hardlink itself.
    Patch {
        output: "patched5_hardlink_later.rar",
        base: "cmdr5_links.rar",
        apply: |b| rar5_redirect(b, "links/hard.txt", "links/zzzz.txt"),
    },
    Patch {
        output: "patched5_hardlink_to_symlink.rar",
        base: "cmdr5_links.rar",
        apply: |b| rar5_redirect(b, "links/hard.txt", "links/syml.txt"),
    },
    Patch {
        output: "patched5_hardlink_self.rar",
        base: "cmdr5_links.rar",
        apply: |b| rar5_redirect(b, "links/hard.txt", "links/hard.txt"),
    },
    // File flag 0x8: "unpacked size unknown" on a compressed entry.
    Patch {
        output: "patched5_unknown_size.rar",
        base: "cmdr5_compressed.rar",
        apply: |b| rar5_set_file_flag(b, "story.txt", 0x8),
    },
    // A KDF iteration count of 2^25, one past the cap.
    Patch {
        output: "patched5_lg2_count_25.rar",
        base: "cmdr5_encrypted.rar",
        apply: |b| rar5_set_lg2_count(b, 25),
    },
    // Every password check value zeroed, which proves nothing: a wrong password
    // then shows only when the data fails to decode or verify.
    Patch {
        output: "patched5_no_check.rar",
        base: "cmdr5_encrypted.rar",
        apply: rar5_zero_check_values,
    },
    // RAR 7's large-dictionary algorithm (version 1) with an 8 GiB dictionary. `rar`
    // itself shrinks a dictionary to fit small input, so only a patch can make one.
    Patch {
        output: "patched5_dict_8g_v1.rar",
        base: "cmdr5_compressed.rar",
        apply: |b| rar5_set_comp_info(b, "story.txt", |info| (info & !0x3f & !(0x1f << 10)) | 1 | (16 << 10)),
    },
    // A 2 GiB version-0 dictionary on tiny content: must still open.
    Patch {
        output: "patched5_dict_2g.rar",
        base: "cmdr5_compressed.rar",
        apply: |b| rar5_set_comp_info(b, "story.txt", |info| (info & !(0x1f << 10)) | (14 << 10)),
    },
    // RAR4: a name that climbs out (RAR4 separators are `\`), and a RAR 1.5 method.
    Patch {
        output: "patched4_dotdot.rar",
        base: "cmdr4_names.rar",
        apply: |b| rar4_rename(b, "abcevil.txt", "..\\evil.txt"),
    },
    Patch {
        output: "patched4_unp_ver_15.rar",
        base: "cmdr4_normal.rar",
        apply: |b| rar4_set_unp_ver(b, "story.txt", 15),
    },
];

const RAR5_SIGNATURE_LEN: usize = 8;
const RAR4_SIGNATURE_LEN: usize = 7;

fn read_vint(b: &[u8], pos: &mut usize) -> u64 {
    let mut value = 0u64;
    for shift in (0..70).step_by(7) {
        let byte = b[*pos];
        *pos += 1;
        value |= u64::from(byte & 0x7f) << shift;
        if byte & 0x80 == 0 {
            return value;
        }
    }
    panic!("vint longer than ten bytes");
}

fn vint_bytes(mut value: u64) -> Vec<u8> {
    let mut out = Vec::new();
    loop {
        let low = (value & 0x7f) as u8;
        value >>= 7;
        if value == 0 {
            out.push(low);
            return out;
        }
        out.push(low | 0x80);
    }
}

fn usize_of(v: u64) -> usize {
    usize::try_from(v).expect("fixture field fits usize")
}

/// One RAR5 block: `body` runs from the header type through the extra area (what
/// the header-size vint counts); `data_len` bytes of data follow it.
struct Rar5Header {
    start: usize,
    body: Range<usize>,
    kind: u64,
    extra: Range<usize>,
}

fn rar5_headers(b: &[u8]) -> Vec<Rar5Header> {
    let mut headers = Vec::new();
    let mut pos = RAR5_SIGNATURE_LEN;
    while pos < b.len() {
        let start = pos;
        let mut p = start + 4;
        let size = usize_of(read_vint(b, &mut p));
        let body = p..p + size;
        let kind = read_vint(b, &mut p);
        let flags = read_vint(b, &mut p);
        let extra_len = if flags & 0x1 != 0 {
            usize_of(read_vint(b, &mut p))
        } else {
            0
        };
        let data_len = if flags & 0x2 != 0 {
            usize_of(read_vint(b, &mut p))
        } else {
            0
        };
        let extra = body.end - extra_len..body.end;
        pos = body.end + data_len;
        headers.push(Rar5Header {
            start,
            body,
            kind,
            extra,
        });
        if kind == 5 {
            break;
        }
    }
    headers
}

/// Byte ranges of a RAR5 file header's patchable fields.
struct Rar5File {
    header: Rar5Header,
    file_flags: Range<usize>,
    comp_info: Range<usize>,
    name: Range<usize>,
}

fn rar5_file(b: &[u8], name: &str) -> Rar5File {
    for header in rar5_headers(b) {
        if header.kind != 2 {
            continue;
        }
        let mut p = header.body.start;
        let _kind = read_vint(b, &mut p);
        let flags = read_vint(b, &mut p);
        if flags & 0x1 != 0 {
            read_vint(b, &mut p);
        }
        if flags & 0x2 != 0 {
            read_vint(b, &mut p);
        }
        let flags_start = p;
        let file_flags = read_vint(b, &mut p);
        let file_flags_range = flags_start..p;
        read_vint(b, &mut p); // unpacked size
        read_vint(b, &mut p); // attributes
        if file_flags & 0x2 != 0 {
            p += 4; // mtime
        }
        if file_flags & 0x4 != 0 {
            p += 4; // data CRC32
        }
        let comp_start = p;
        read_vint(b, &mut p);
        let comp_info = comp_start..p;
        read_vint(b, &mut p); // host OS
        let name_len = usize_of(read_vint(b, &mut p));
        let name_range = p..p + name_len;
        if &b[name_range.clone()] == name.as_bytes() {
            return Rar5File {
                header,
                file_flags: file_flags_range,
                comp_info,
                name: name_range,
            };
        }
    }
    panic!("no RAR5 file header named {name}");
}

/// The extra-area records of a header: `(type, data range)`.
fn rar5_extra_records(b: &[u8], header: &Rar5Header) -> Vec<(u64, Range<usize>)> {
    let mut records = Vec::new();
    let mut p = header.extra.start;
    while p < header.extra.end {
        let size = usize_of(read_vint(b, &mut p));
        let end = p + size;
        let kind = read_vint(b, &mut p);
        records.push((kind, p..end));
        p = end;
    }
    records
}

/// Replaces `range` (inside `header`'s body) with `new`, then re-encodes the header
/// size and recomputes the header CRC. A change in length is fine outside the extra
/// area; inside it, the extra-area size would need re-encoding too, so it's refused.
fn rar5_rewrite_header(b: &mut Vec<u8>, header: &Rar5Header, range: Range<usize>, new: &[u8]) {
    assert!(
        range.start >= header.extra.end || range.end <= header.extra.start || new.len() == range.len(),
        "a patch inside the extra area must keep its length"
    );
    let mut body = b[header.body.start..range.start].to_vec();
    body.extend_from_slice(new);
    body.extend_from_slice(&b[range.end..header.body.end]);
    let mut covered = vint_bytes(body.len() as u64);
    covered.extend_from_slice(&body);
    let mut rebuilt = crc32fast::hash(&covered).to_le_bytes().to_vec();
    rebuilt.extend_from_slice(&covered);
    b.splice(header.start..header.body.end, rebuilt);
}

fn rar5_rename(b: &mut Vec<u8>, from: &str, to: &str) {
    assert_eq!(from.len(), to.len(), "a rename keeps the name length");
    let file = rar5_file(b, from);
    rar5_rewrite_header(b, &file.header, file.name, to.as_bytes());
}

/// Points a redirection record (type 5: redirection type, flags, name length, name)
/// at `target`.
fn rar5_redirect(b: &mut Vec<u8>, entry: &str, target: &str) {
    let file = rar5_file(b, entry);
    let (_, data) = rar5_extra_records(b, &file.header)
        .into_iter()
        .find(|(kind, _)| *kind == 5)
        .expect("entry has a redirection record");
    let mut p = data.start;
    read_vint(b, &mut p); // redirection type
    read_vint(b, &mut p); // flags
    let len = usize_of(read_vint(b, &mut p));
    assert_eq!(len, target.len(), "a redirect patch keeps the target length");
    rar5_rewrite_header(b, &file.header, p..p + len, target.as_bytes());
}

fn rar5_set_file_flag(b: &mut Vec<u8>, entry: &str, bit: u64) {
    let file = rar5_file(b, entry);
    let mut p = file.file_flags.start;
    let flags = read_vint(b, &mut p) | bit;
    rar5_rewrite_header(b, &file.header, file.file_flags, &vint_bytes(flags));
}

fn rar5_set_comp_info(b: &mut Vec<u8>, entry: &str, change: fn(u64) -> u64) {
    let file = rar5_file(b, entry);
    let mut p = file.comp_info.start;
    let info = change(read_vint(b, &mut p));
    rar5_rewrite_header(b, &file.header, file.comp_info, &vint_bytes(info));
}

/// Sets every file encryption record's (type 1: version, flags, then the
/// `lg2_count` byte) iteration exponent.
fn rar5_set_lg2_count(b: &mut Vec<u8>, lg2_count: u8) {
    rar5_edit_encryption_records(b, |b, header, at| {
        rar5_rewrite_header(b, header, at..at + 1, &[lg2_count])
    });
}

/// Zeroes each encryption record's password check value (after the KDF count,
/// the 16-byte salt, and the 16-byte IV).
fn rar5_zero_check_values(b: &mut Vec<u8>) {
    rar5_edit_encryption_records(b, |b, header, at| {
        let check = at + 1 + 16 + 16;
        rar5_rewrite_header(b, header, check..check + 12, &[0; 12]);
    });
}

/// Runs `edit` on every file's encryption record, with the record's KDF-count
/// offset.
fn rar5_edit_encryption_records(b: &mut Vec<u8>, edit: impl Fn(&mut Vec<u8>, &Rar5Header, usize)) {
    let starts: Vec<usize> = rar5_headers(b)
        .iter()
        .filter(|h| h.kind == 2)
        .map(|h| h.start)
        .collect();
    // Patch from the back: an equal-length edit keeps earlier offsets valid anyway,
    // but walking backward doesn't depend on it.
    for start in starts.into_iter().rev() {
        let header = rar5_headers(b)
            .into_iter()
            .find(|h| h.start == start)
            .expect("header still there");
        let (_, data) = rar5_extra_records(b, &header)
            .into_iter()
            .find(|(kind, _)| *kind == 1)
            .expect("encrypted entry has an encryption record");
        let mut p = data.start;
        read_vint(b, &mut p); // version
        read_vint(b, &mut p); // flags
        edit(b, &header, p);
    }
}

/// A RAR4 block's `(start, head_size)`, walking marker to end-of-archive.
fn rar4_blocks(b: &[u8]) -> Vec<(usize, usize)> {
    let mut blocks = Vec::new();
    let mut pos = RAR4_SIGNATURE_LEN;
    while pos + 7 <= b.len() {
        let kind = b[pos + 2];
        let flags = u16::from_le_bytes([b[pos + 3], b[pos + 4]]);
        let head_size = usize::from(u16::from_le_bytes([b[pos + 5], b[pos + 6]]));
        let add_size = if flags & 0x8000 != 0 {
            usize_of(u64::from(u32::from_le_bytes([
                b[pos + 7],
                b[pos + 8],
                b[pos + 9],
                b[pos + 10],
            ])))
        } else {
            0
        };
        blocks.push((pos, head_size));
        if kind == 0x7b {
            break;
        }
        pos += head_size + add_size;
    }
    blocks
}

/// The RAR4 file block named `name`: `(start, head_size)`. Names sit at offset 32
/// (no `LHD_LARGE` in our fixtures), their length at 26.
fn rar4_file(b: &[u8], name: &str) -> (usize, usize) {
    rar4_blocks(b)
        .into_iter()
        .find(|&(start, _)| {
            let len = usize::from(u16::from_le_bytes([b[start + 26], b[start + 27]]));
            b[start + 2] == 0x74 && b.get(start + 32..start + 32 + len) == Some(name.as_bytes())
        })
        .unwrap_or_else(|| panic!("no RAR4 file block named {name}"))
}

/// `HEAD_CRC` is the low 16 bits of CRC32 over the header from `HEAD_TYPE` on.
fn rar4_fix_crc(b: &mut [u8], (start, head_size): (usize, usize)) {
    let crc = (crc32fast::hash(&b[start + 2..start + head_size]) & 0xffff) as u16;
    b[start..start + 2].copy_from_slice(&crc.to_le_bytes());
}

fn rar4_rename(b: &mut [u8], from: &str, to: &str) {
    assert_eq!(from.len(), to.len(), "a rename keeps the name length");
    let block = rar4_file(b, from);
    b[block.0 + 32..block.0 + 32 + to.len()].copy_from_slice(to.as_bytes());
    rar4_fix_crc(b, block);
}

/// `UNP_VER` sits at offset 24 of a RAR4 file block.
fn rar4_set_unp_ver(b: &mut [u8], entry: &str, version: u8) {
    let block = rar4_file(b, entry);
    b[block.0 + 24] = version;
    rar4_fix_crc(b, block);
}
