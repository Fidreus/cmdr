//! RAR 4 blocks (archives written by RAR 1.5 through 6.x with `-ma4`), parsed
//! from byte slices (sans-IO). [`read_block`] answers either a parsed block or
//! "need N bytes from this block's start"; the walk driver (`walk.rs`) owns the
//! I/O. Field layouts follow RARLAB's RAR 2.x–4.x technote (shipped as
//! `technote.txt` with RAR 4 and earlier) and libarchive's
//! `archive_read_support_format_rar.c` (BSD-2), checked against the fixtures.
//!
//! Every block starts `HEAD_CRC` (u16), `HEAD_TYPE` (u8), `HEAD_FLAGS` (u16),
//! `HEAD_SIZE` (u16), all little-endian; `HEAD_SIZE` counts the whole header,
//! and a block with flag 0x8000 has a data area after it. Every size is
//! attacker-chosen, so each field is read through the bounds-checked cursor over
//! exactly `HEAD_SIZE` bytes.

use jiff::ToSpan;
use jiff::civil::DateTime;

use super::super::error::ArchiveError;
use super::super::zip_times::dos_wall_clock;
use super::entry::Encryption;
use super::vint::{Fields, Step, corrupt};

/// The RAR 4 signature's length (it's a marker block of its own); blocks start
/// right after it.
pub(super) const SIGNATURE_LEN: u64 = 7;

/// The fixed part every block starts with, and so the smallest `HEAD_SIZE`.
pub(super) const BLOCK_PREFIX_LEN: usize = 7;

// Block types.
const MAIN_HEAD: u8 = 0x73;
const FILE_HEAD: u8 = 0x74;
const NEWSUB_HEAD: u8 = 0x7a;
const ENDARC_HEAD: u8 = 0x7b;

// End of archive flags.
const EARC_NEXT_VOLUME: u16 = 0x01;
const EARC_DATACRC: u16 = 0x02;
const EARC_VOLNUMBER: u16 = 0x08;

/// Any block: a data area of `ADD_SIZE` bytes follows the header.
const LONG_BLOCK: u16 = 0x8000;

// Main header flags.
const MHD_VOLUME: u16 = 0x01;
const MHD_NEWNUMBERING: u16 = 0x10;
const MHD_PASSWORD: u16 = 0x80;
const MHD_FIRSTVOLUME: u16 = 0x100;
const MHD_ENCRYPTVER: u16 = 0x200;

// File header flags.
const LHD_SPLIT_BEFORE: u16 = 0x01;
const LHD_SPLIT_AFTER: u16 = 0x02;
const LHD_PASSWORD: u16 = 0x04;
const LHD_SOLID: u16 = 0x10;
/// The dictionary bits; all three set means a directory.
const LHD_DIRECTORY: u16 = 0xe0;
const LHD_LARGE: u16 = 0x100;
const LHD_UNICODE: u16 = 0x200;
const LHD_SALT: u16 = 0x400;
const LHD_EXTTIME: u16 = 0x1000;

/// `METHOD` 0x30 ("store"); 0x31–0x35 are the compression levels.
const METHOD_STORED: u8 = 0x30;

/// The DOS directory attribute.
const DOS_DIRECTORY: u32 = 0x10;
// Unix `st_mode` file types.
const S_IFMT: u32 = 0o170_000;
const S_IFDIR: u32 = 0o040_000;
const S_IFLNK: u32 = 0o120_000;

/// One parsed RAR 4 block.
pub(super) struct Block {
    /// `HEAD_SIZE`: the header's length; its data area (if any) starts right
    /// after.
    pub len: usize,
    /// The data area's length (the packed size, for a file header).
    pub data_size: u64,
    pub body: Body,
}

pub(super) enum Body {
    Main(MainHeader),
    File(Box<FileHeader>),
    /// A new-style sub-block (0x7a: `CMT`, `RR`, `AV`, …): never a node.
    Service,
    /// The end of archive block: the walk stops here.
    End(EndBlock),
    /// An old-style block (0x75 comment, 0x76 authenticity, 0x77 sub-block,
    /// 0x78 recovery record, 0x79 signature) or a type this parser doesn't know,
    /// skipped by its sizes.
    Skipped,
}

pub(super) struct MainHeader {
    /// The archive is one part of a multi-volume set.
    pub volume: bool,
    /// The set's first part (RAR 3.0 and later set it; older writers don't).
    pub first_volume: bool,
    /// Every later block is encrypted (`rar -hp`).
    pub encrypted_headers: bool,
    /// The set names its parts `name.partN.rar` (flag 0x10), not `name.rNN`.
    pub numbered_parts: bool,
}

/// What an end of archive block says about the set.
pub(super) struct EndBlock {
    /// Flag 0x01: another part follows this one.
    pub next_volume: bool,
    /// The part's position in its set (0 for the first), when recorded (flag
    /// 0x08).
    pub volume_number: Option<u16>,
}

/// A file header, decoded into what the listing and the readers need.
pub(super) struct FileHeader {
    /// The decoded stored name, `/`-separated like RAR 5's (RAR 4 stores `\`,
    /// which every RAR tool shows as a folder separator).
    pub name: String,
    pub kind: FileKind,
    pub unpacked_size: u64,
    pub crc32: u32,
    /// The DOS time as the writer's wall clock, plus the extended-time record's
    /// odd second. The zone is the walk's to apply.
    pub mtime: Option<DateTime>,
    /// The low nine permission bits, for a Unix host only.
    pub mode: Option<u32>,
    pub stored: bool,
    /// `UNP_VER`: the algorithm compressed data needs (15, 20, 26, 29, 36).
    pub unp_ver: u8,
    /// Continues the previous file's dictionary.
    pub solid: bool,
    /// `Some` when the data is encrypted (with its salt, when recorded).
    pub encryption: Option<Encryption>,
    /// The data continues from the previous volume.
    pub split_before: bool,
    /// The data continues in the next volume.
    pub split_after: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum FileKind {
    File,
    Dir,
    /// A Unix symlink: its (stored) data is the target, and it extracts to
    /// nothing.
    Symlink,
}

/// Parses the block at the start of `buf`.
pub(super) fn read_block(buf: &[u8]) -> Result<Step<Block>, ArchiveError> {
    if buf.len() < BLOCK_PREFIX_LEN {
        return Ok(Step::Need(BLOCK_PREFIX_LEN));
    }
    let stored_crc = u16::from_le_bytes([buf[0], buf[1]]);
    let kind = buf[2];
    let flags = u16::from_le_bytes([buf[3], buf[4]]);
    let len = usize::from(u16::from_le_bytes([buf[5], buf[6]]));
    // A block shorter than its own prefix would leave the walk where it is.
    if len < BLOCK_PREFIX_LEN {
        return Err(corrupt("a block too small to hold its own header"));
    }
    if buf.len() < len {
        return Ok(Step::Need(len));
    }
    let header = &buf[..len];
    let mut fields = Fields::new(&header[BLOCK_PREFIX_LEN..]);
    let check_crc = || {
        // The low 16 bits of the CRC32 from `HEAD_TYPE` to the header's end.
        if crc32fast::hash(&header[2..]) as u16 == stored_crc {
            Ok(())
        } else {
            Err(corrupt("a block header CRC mismatch"))
        }
    };
    let (data_size, body) = match kind {
        MAIN_HEAD => {
            check_crc()?;
            (0, Body::Main(main_header(&mut fields, flags)?))
        }
        FILE_HEAD | NEWSUB_HEAD => {
            check_crc()?;
            let (packed, file) = file_header(&mut fields, flags)?;
            let body = if kind == FILE_HEAD {
                Body::File(Box::new(file))
            } else {
                Body::Service
            };
            (packed, body)
        }
        ENDARC_HEAD => {
            check_crc()?;
            (0, Body::End(end_block(&mut fields, flags)?))
        }
        // Old blocks' CRCs cover different spans per type, and nothing in them
        // reaches the listing but their size; a wrong size lands the walk on a
        // header whose own CRC catches it.
        _ => {
            let added = if flags & LONG_BLOCK != 0 {
                u64::from(fields.u32("added data size")?)
            } else {
                0
            };
            (added, Body::Skipped)
        }
    };
    Ok(Step::Done(Block { len, data_size, body }))
}

fn main_header(fields: &mut Fields<'_>, flags: u16) -> Result<MainHeader, ArchiveError> {
    fields.u16("reserved field")?;
    fields.u32("reserved field")?;
    // RAR 3.0+ records the encryption version here; it shifts nothing else.
    if flags & MHD_ENCRYPTVER != 0 {
        fields.u8("encryption version")?;
    }
    Ok(MainHeader {
        volume: flags & MHD_VOLUME != 0,
        first_volume: flags & MHD_FIRSTVOLUME != 0,
        encrypted_headers: flags & MHD_PASSWORD != 0,
        numbered_parts: flags & MHD_NEWNUMBERING != 0,
    })
}

/// An end block's optional fields: the archive's data CRC (flag 0x02, unused
/// here), then the part's number (flag 0x08). A writer that sets neither
/// leaves the block at its seven-byte prefix.
fn end_block(fields: &mut Fields<'_>, flags: u16) -> Result<EndBlock, ArchiveError> {
    if flags & EARC_DATACRC != 0 {
        fields.u32("archive data CRC")?;
    }
    let volume_number = if flags & EARC_VOLNUMBER != 0 {
        Some(fields.u16("volume number")?)
    } else {
        None
    };
    Ok(EndBlock {
        next_volume: flags & EARC_NEXT_VOLUME != 0,
        volume_number,
    })
}

/// A file header (or a new-style sub-block, which shares its layout), plus its
/// packed size.
fn file_header(fields: &mut Fields<'_>, flags: u16) -> Result<(u64, FileHeader), ArchiveError> {
    let pack_low = fields.u32("packed size")?;
    let unpacked_low = fields.u32("unpacked size")?;
    let host_os = fields.u8("host OS")?;
    let crc32 = fields.u32("data CRC32")?;
    let ftime = fields.u32("file time")?;
    let unp_ver = fields.u8("unpack version")?;
    let method = fields.u8("method")?;
    let name_len = usize::from(fields.u16("name size")?);
    let attributes = fields.u32("attributes")?;
    let (pack_high, unpacked_high) = if flags & LHD_LARGE != 0 {
        (fields.u32("high packed size")?, fields.u32("high unpacked size")?)
    } else {
        (0, 0)
    };
    let raw_name = fields.bytes(name_len, "name")?;
    let salt = if flags & LHD_SALT != 0 {
        Some(fields.array::<8>("salt")?)
    } else {
        None
    };
    let mut mtime = dos_wall_clock((ftime >> 16) as u16, ftime as u16);
    if flags & LHD_EXTTIME != 0 && ext_time_adds_a_second(fields)? {
        mtime = mtime.and_then(|wall| wall.checked_add(1.second()).ok());
    }

    let host = HostFamily::of(host_os);
    let kind = file_kind(flags, attributes, host);
    let mode = match host {
        HostFamily::Unix => Some(attributes & 0o777).filter(|bits| *bits != 0),
        HostFamily::Dos | HostFamily::Other => None,
    };
    let file = FileHeader {
        name: decode_name(raw_name, flags & LHD_UNICODE != 0).replace('\\', "/"),
        kind,
        unpacked_size: (u64::from(unpacked_high) << 32) | u64::from(unpacked_low),
        crc32,
        mtime,
        mode,
        stored: method == METHOD_STORED,
        unp_ver,
        solid: flags & LHD_SOLID != 0,
        encryption: (flags & LHD_PASSWORD != 0).then_some(Encryption::Rar4 { salt, unp_ver }),
        split_before: flags & LHD_SPLIT_BEFORE != 0,
        split_after: flags & LHD_SPLIT_AFTER != 0,
    };
    Ok(((u64::from(pack_high) << 32) | u64::from(pack_low), file))
}

/// Walks the extended-time record (file flag 0x1000) and answers whether its
/// mtime part adds a second to the DOS time (whose seconds are even).
///
/// A `u16` of flags holds four nibbles, mtime in the top one, then ctime,
/// atime, and archive time: bit 0x8 "present", bit 0x4 "add one second", the
/// low two bits the count of sub-second bytes that follow. Every time but mtime
/// (which is the header's own DOS time) carries a DOS time `u32` first. The
/// tree keeps whole seconds, so the sub-second bytes are only skipped.
fn ext_time_adds_a_second(fields: &mut Fields<'_>) -> Result<bool, ArchiveError> {
    let flags = fields.u16("extended time flags")?;
    let mut adds_a_second = false;
    for index in 0..4 {
        let nibble = (flags >> (12 - 4 * index)) & 0xf;
        if nibble & 0x8 == 0 {
            continue;
        }
        if index == 0 {
            adds_a_second = nibble & 0x4 != 0;
        } else {
            fields.u32("extended time")?;
        }
        fields.bytes(usize::from(nibble & 0x3), "extended time precision")?;
    }
    Ok(adds_a_second)
}

/// How a host OS records file types in `ATTR`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum HostFamily {
    /// MS-DOS, OS/2, Windows (0–2): DOS attributes.
    Dos,
    /// Unix (3): `st_mode`.
    Unix,
    /// Mac OS, BeOS, and anything later: only the header flags say "directory".
    Other,
}

impl HostFamily {
    fn of(host_os: u8) -> Self {
        match host_os {
            0..=2 => Self::Dos,
            3 => Self::Unix,
            _ => Self::Other,
        }
    }
}

fn file_kind(flags: u16, attributes: u32, host: HostFamily) -> FileKind {
    let dir_by_attributes = match host {
        HostFamily::Dos => attributes & DOS_DIRECTORY != 0,
        HostFamily::Unix => attributes & S_IFMT == S_IFDIR,
        HostFamily::Other => false,
    };
    if flags & LHD_DIRECTORY == LHD_DIRECTORY || dir_by_attributes {
        FileKind::Dir
    } else if host == HostFamily::Unix && attributes & S_IFMT == S_IFLNK {
        FileKind::Symlink
    } else {
        FileKind::File
    }
}

/// Decodes a stored RAR 4 name, best-effort and never panicking.
///
/// With file flag 0x200, the name is `OEM bytes \0 encoded UTF-16` (RAR's
/// high-byte compression, decoded by [`decode_unicode`]), or, with no zero byte,
/// UTF-8 throughout. Without it the bytes are the writer's OEM code page: UTF-8
/// from a Unix host as a rule, CP437 from a DOS or Windows one, so valid UTF-8
/// reads as UTF-8 and anything else as CP437.
pub(super) fn decode_name(raw: &[u8], unicode: bool) -> String {
    match raw.iter().position(|b| *b == 0) {
        Some(nul) if unicode => decode_unicode(&raw[..nul], &raw[nul + 1..], raw.len()),
        _ if unicode => String::from_utf8_lossy(raw).into_owned(),
        _ => decode_oem(raw),
    }
}

fn decode_oem(raw: &[u8]) -> String {
    match std::str::from_utf8(raw) {
        Ok(text) => text.to_owned(),
        Err(_) => raw
            .iter()
            .map(|&b| {
                if b < 0x80 {
                    char::from(b)
                } else {
                    CP437_HIGH[usize::from(b - 0x80)]
                }
            })
            .collect(),
    }
}

/// RAR's encoded Unicode name: a high byte, then groups of four two-bit opcodes
/// (a flags byte each), each opcode one of: a low byte with high byte 0; a low
/// byte with the shared high byte; a full UTF-16 unit; or a run copying (and
/// optionally shifting) the OEM name's bytes at the same positions. Described
/// by libarchive's `read_header` (BSD-2). The output is capped at `max_units`
/// (the stored name's length), so a hostile run can't grow it.
fn decode_unicode(oem: &[u8], encoded: &[u8], max_units: usize) -> String {
    let Some((&high, mut rest)) = encoded.split_first() else {
        return decode_oem(oem);
    };
    let high = u16::from(high) << 8;
    let mut units: Vec<u16> = Vec::with_capacity(max_units);
    let mut flags = 0u8;
    let mut bits = 0u32;
    // Every pass consumes at least one byte or ends, so this terminates.
    while units.len() < max_units {
        if bits == 0 {
            let Some(byte) = take(&mut rest) else { break };
            flags = byte;
            bits = 8;
        }
        bits -= 2;
        match (flags >> bits) & 0x3 {
            0 => {
                let Some(low) = take(&mut rest) else { break };
                units.push(u16::from(low));
            }
            1 => {
                let Some(low) = take(&mut rest) else { break };
                units.push(high | u16::from(low));
            }
            2 => {
                let (Some(low), Some(hi)) = (take(&mut rest), take(&mut rest)) else {
                    break;
                };
                units.push(u16::from_le_bytes([low, hi]));
            }
            _ => {
                let Some(run) = take(&mut rest) else { break };
                let correction = if run & 0x80 != 0 {
                    let Some(correction) = take(&mut rest) else { break };
                    Some(correction)
                } else {
                    None
                };
                for _ in 0..usize::from(run & 0x7f) + 2 {
                    let Some(&byte) = oem.get(units.len()).filter(|_| units.len() < max_units) else {
                        break;
                    };
                    units.push(match correction {
                        Some(correction) => high | u16::from(byte.wrapping_add(correction)),
                        None => u16::from(byte),
                    });
                }
            }
        }
    }
    if let Some(end) = units.iter().position(|unit| *unit == 0) {
        units.truncate(end);
    }
    String::from_utf16_lossy(&units)
}

/// Takes the next byte off the front of `rest`.
fn take(rest: &mut &[u8]) -> Option<u8> {
    let (&byte, tail) = rest.split_first()?;
    *rest = tail;
    Some(byte)
}

/// Code page 437's upper half (0x80–0xFF), the DOS OEM code page RAR wrote
/// names in on DOS and Windows hosts without the Unicode flag.
const CP437_HIGH: [char; 128] = [
    'Ç', 'ü', 'é', 'â', 'ä', 'à', 'å', 'ç', 'ê', 'ë', 'è', 'ï', 'î', 'ì', 'Ä', 'Å', //
    'É', 'æ', 'Æ', 'ô', 'ö', 'ò', 'û', 'ù', 'ÿ', 'Ö', 'Ü', '¢', '£', '¥', '₧', 'ƒ', //
    'á', 'í', 'ó', 'ú', 'ñ', 'Ñ', 'ª', 'º', '¿', '⌐', '¬', '½', '¼', '¡', '«', '»', //
    '░', '▒', '▓', '│', '┤', '╡', '╢', '╖', '╕', '╣', '║', '╗', '╝', '╜', '╛', '┐', //
    '└', '┴', '┬', '├', '─', '┼', '╞', '╟', '╚', '╔', '╩', '╦', '╠', '═', '╬', '╧', //
    '╨', '╤', '╥', '╙', '╘', '╒', '╓', '╫', '╪', '┘', '┌', '█', '▄', '▌', '▐', '▀', //
    'α', 'ß', 'Γ', 'π', 'Σ', 'σ', 'µ', 'τ', 'Φ', 'Θ', 'Ω', 'δ', '∞', 'φ', 'ε', '∩', //
    '≡', '±', '≥', '≤', '⌠', '⌡', '÷', '≈', '°', '∙', '·', '√', 'ⁿ', '²', '■', '\u{a0}',
];

#[cfg(test)]
#[path = "v4_test.rs"]
mod tests;
