//! Photos: our own walks find the EXIF block (JPEG, PNG, WebP, TIFF-based RAW,
//! Canon CR3, Fuji RAF, JPEG XL) by seeking past image data, and `kamadak-exif`
//! parses it. Its own container
//! code reads JPEG scans, PNG `IDAT`s, and whole TIFFs through to find a block,
//! which would spend a file's whole byte budget on pixels; we keep it for HEIF
//! only, whose walk seeks.

use std::io::{self, BufReader, Read, Seek, SeekFrom};

use exif::{Context, Exif, Field, In, Tag, Value};
use jiff::civil::DateTime;

use crate::bytes::{be_u16, be_u32, file_len, le_u32, read_exact_at, read_up_to_at, read_vec_at};
use crate::isobmff::{atom_at, children, find_moov};
use crate::types::{GpsPosition, MediaFacts, Ratio, ReadError};

/// How much of a TIFF-based RAW we read: its IFDs and EXIF sit at the start,
/// and the pixels after them are never needed.
const TIFF_HEAD_BYTES: usize = 256 * 1024;

/// The most segments or chunks a walk visits before it gives up on the file.
const MAX_STEPS: usize = 4096;

const PNG_SIGNATURE: &[u8; 8] = b"\x89PNG\r\n\x1a\n";

/// A Fuji RAF starts with this, then a fixed header of big-endian offsets: its
/// JPEG preview's at byte 84, and its own directory's offset and length at 92.
const RAF_SIGNATURE: &[u8; 16] = b"FUJIFILMCCD-RAW ";
const RAF_PREVIEW_AT: u64 = 84;
const RAF_DIRECTORY_AT: u64 = 92;
/// The RAF directory's entry for the photo's size after the sensor's border is
/// cropped: height, then width, big-endian `u16`s.
const RAF_CROPPED_SIZE: u16 = 0x0111;
/// The most of a RAF directory we read; Fuji's run about 22 KiB.
const MAX_RAF_DIRECTORY: u64 = 64 * 1024;

/// A Canon CR3 is ISO-BMFF with this major brand. Its EXIF sits in `moov`'s
/// Canon `uuid` box as plain TIFF blocks: `CMT1` is IFD0 (make, model), `CMT2`
/// the EXIF IFD (date, lens, ISO), each with its own TIFF header.
const CR3_BRAND: &[u8; 4] = b"crx ";
const CANON_UUID: [u8; 16] = [
    0x85, 0xC0, 0xB6, 0x87, 0x82, 0x0F, 0x11, 0xE0, 0x81, 0x11, 0xF4, 0xCE, 0x46, 0x2B, 0x6A, 0x48,
];

/// A JPEG XL in its container starts with this signature box. A bare codestream
/// (`FF 0A`) has no boxes, so no EXIF.
const JXL_SIGNATURE: &[u8; 12] = b"\0\0\0\x0cJXL \r\n\x87\n";
const JXL_CODESTREAM: &[u8; 2] = b"\xff\x0a";
/// The most a JPEG XL `Exif` box may hold, stored or once decompressed: a
/// camera's runs to tens of KiB, so more is garbage and isn't read.
const MAX_JXL_EXIF: u64 = 1024 * 1024;

/// The most one CR3 `CMTn` block may hold: Canon's are a few KiB, so a bigger
/// one is garbage and is read no further than this.
const MAX_CR3_BLOCK: u64 = 256 * 1024;

/// `NewSubfileType`, which `kamadak-exif` doesn't name: 1 marks IFD0 as a
/// reduced-size preview (DNG, NEF), whose size isn't the photo's.
const NEW_SUBFILE_TYPE: Tag = Tag(Context::Tiff, 0x00FE);

/// What a container walk found: the EXIF block, and the container's own pixel
/// size when it states one.
#[derive(Default)]
struct Found {
    block: Option<Vec<u8>>,
    width: Option<i64>,
    height: Option<i64>,
}

/// Every EXIF field `reader`'s photo carries, by its content, whatever its name
/// says (a `.jpg` that's really a PNG reads as a PNG). A photo without EXIF has
/// no fields but its size; content we don't know is `NotSupported`. A reader
/// that ends early (a prefix of a file, read from inside an archive) is a file
/// that ends there: what lies past it is simply not found.
pub fn read_photo<R: Read + Seek>(reader: &mut R) -> Result<MediaFacts, ReadError> {
    let mut head = [0u8; 16];
    let len = read_up_to_at(reader, 0, &mut head).map_err(ReadError::from_io)?;
    let head = &head[..len];
    let found = if head.starts_with(&[0xFF, 0xD8, 0xFF]) {
        jpeg(reader)
    } else if head.starts_with(PNG_SIGNATURE) {
        png(reader)
    } else if head.get(..4) == Some(b"RIFF") && head.get(8..12) == Some(b"WEBP") {
        webp(reader)
    } else if let Some(signature) = tiff_signature(head) {
        tiff(reader, signature)
    } else if head.starts_with(JXL_SIGNATURE) {
        jxl(reader)
    } else if head.starts_with(JXL_CODESTREAM) {
        // A bare JPEG XL codestream: a photo, with nowhere to keep EXIF.
        Ok(Found::default())
    } else if head.starts_with(RAF_SIGNATURE) {
        raf(reader)
    } else if head.get(4..8) == Some(b"ftyp") && head.get(8..12) == Some(CR3_BRAND) {
        return cr3(reader);
    } else if head.get(4..8) == Some(b"ftyp") {
        return heif(reader);
    } else {
        return Err(ReadError::NotSupported);
    }
    .map_err(ReadError::from_io)?;
    let exif = found.block.map(parse_block).transpose()?.flatten();
    let mut facts = exif.as_ref().map(facts_from_exif).unwrap_or_default();
    if let (Some(width), Some(height)) = (found.width, found.height) {
        // The frame's own size beats EXIF's, which an editor's crop may leave stale.
        facts.width = Some(width);
        facts.height = Some(height);
    }
    Ok(facts)
}

/// JPEG: the segments before the scan. `APP1` with `Exif\0\0` is the block, a
/// frame header (`SOFn`) the size. The scan (`SOS`) ends the walk unread.
fn jpeg<R: Read + Seek>(reader: &mut R) -> io::Result<Found> {
    jpeg_at(reader, 0)
}

/// [`jpeg`] for a JPEG that starts at `start` (a RAW's embedded preview).
fn jpeg_at<R: Read + Seek>(reader: &mut R, start: u64) -> io::Result<Found> {
    let mut found = Found::default();
    let mut pos = start + 2;
    for _ in 0..MAX_STEPS {
        let mut marker = [0u8; 4];
        if !read_exact_at(reader, pos, &mut marker)? || marker[0] != 0xFF {
            break;
        }
        match marker[1] {
            // Fill bytes before a marker.
            0xFF => {
                pos += 1;
                continue;
            }
            // Stand-alone markers carry no length.
            0x01 | 0xD0..=0xD7 => {
                pos += 2;
                continue;
            }
            // The scan or the end: nothing after it is metadata we read.
            0xDA | 0xD9 => break,
            _ => {}
        }
        let len = u64::from(be_u16(&marker, 2).unwrap_or(0));
        if len < 2 {
            break;
        }
        let data = pos + 4;
        let data_len = len - 2;
        match marker[1] {
            0xE1 if found.block.is_none() => {
                if let Some(segment) = read_vec_at(reader, data, data_len)?
                    && let Some(block) = segment.strip_prefix(b"Exif\0\0")
                {
                    found.block = Some(block.to_vec());
                }
            }
            // Every SOFn but DHT (C4), JPG (C8), and DAC (CC).
            0xC0..=0xCF if !matches!(marker[1], 0xC4 | 0xC8 | 0xCC) => {
                let mut frame = [0u8; 5];
                if read_exact_at(reader, data, &mut frame)? {
                    found.height = be_u16(&frame, 1).map(i64::from).filter(|h| *h > 0);
                    found.width = be_u16(&frame, 3).map(i64::from).filter(|w| *w > 0);
                }
            }
            _ => {}
        }
        pos = data + data_len;
    }
    Ok(found)
}

/// PNG: the chunks before the image data. `IHDR` is the size, `eXIf` the block.
/// The walk stops at the first `IDAT`: an encoder may split the pixels into
/// thousands of chunks, and walking them would fetch the whole file.
fn png<R: Read + Seek>(reader: &mut R) -> io::Result<Found> {
    let mut found = Found::default();
    let mut pos = PNG_SIGNATURE.len() as u64;
    for _ in 0..MAX_STEPS {
        let mut header = [0u8; 8];
        if !read_exact_at(reader, pos, &mut header)? {
            break;
        }
        let len = u64::from(be_u32(&header, 0).unwrap_or(0));
        let data = pos + 8;
        match &header[4..8] {
            b"IHDR" => {
                let mut size = [0u8; 8];
                if read_exact_at(reader, data, &mut size)? {
                    found.width = be_u32(&size, 0).map(i64::from).filter(|w| *w > 0);
                    found.height = be_u32(&size, 4).map(i64::from).filter(|h| *h > 0);
                }
            }
            b"eXIf" => found.block = read_vec_at(reader, data, len)?,
            b"IDAT" | b"IEND" => break,
            _ => {}
        }
        // Data, then a four-byte CRC.
        pos = data + len + 4;
    }
    Ok(found)
}

/// WebP: RIFF chunks. `VP8X` is the canvas size, `EXIF` the block (some writers
/// keep JPEG's `Exif\0\0` in front of it).
fn webp<R: Read + Seek>(reader: &mut R) -> io::Result<Found> {
    let mut found = Found::default();
    let mut riff = [0u8; 12];
    if !read_exact_at(reader, 0, &mut riff)? {
        return Ok(found);
    }
    let end = (u64::from(le_u32(&riff, 4).unwrap_or(0)) + 8).min(file_len(reader)?);
    let mut pos = 12;
    for _ in 0..MAX_STEPS {
        let mut header = [0u8; 8];
        if pos + 8 > end || !read_exact_at(reader, pos, &mut header)? {
            break;
        }
        let len = u64::from(le_u32(&header, 4).unwrap_or(0));
        let data = pos + 8;
        if data + len > end {
            break;
        }
        match &header[..4] {
            b"VP8X" => {
                let mut canvas = [0u8; 10];
                if read_exact_at(reader, data, &mut canvas)? {
                    let u24 = |at: usize| {
                        i64::from(canvas[at]) | i64::from(canvas[at + 1]) << 8 | i64::from(canvas[at + 2]) << 16
                    };
                    found.width = Some(u24(4) + 1);
                    found.height = Some(u24(7) + 1);
                }
            }
            b"EXIF" => {
                found.block = read_vec_at(reader, data, len)?.map(|block| match block.strip_prefix(b"Exif\0\0") {
                    Some(rest) => rest.to_vec(),
                    None => block,
                });
            }
            _ => {}
        }
        // Chunks are padded to an even length.
        pos = data + len + (len % 2);
    }
    Ok(found)
}

/// The byte order a TIFF-based file uses, with the RAW signatures that differ
/// from TIFF's `42` only in their magic number: Olympus ORF (`RO`, `SR`) and
/// Panasonic RW2 (`U`).
fn tiff_signature(head: &[u8]) -> Option<[u8; 4]> {
    match head.get(..4)? {
        b"II*\0" | b"IIRO" | b"IISR" | b"IIU\0" => Some(*b"II*\0"),
        b"MM\0*" | b"MMOR" => Some(*b"MM\0*"),
        _ => None,
    }
}

/// TIFF and its RAW cousins: the whole file is the EXIF block, with offsets from
/// its start. Its head is enough; a value pointing past it is skipped.
fn tiff<R: Read + Seek>(reader: &mut R, signature: [u8; 4]) -> io::Result<Found> {
    let mut head = vec![0u8; TIFF_HEAD_BYTES];
    let len = read_up_to_at(reader, 0, &mut head)?;
    head.truncate(len);
    if let Some(magic) = head.get_mut(..4) {
        magic.copy_from_slice(&signature);
    }
    Ok(Found {
        block: Some(head),
        ..Found::default()
    })
}

/// Fuji RAF: the EXIF of its JPEG preview, found through the header's offset,
/// and read by the JPEG walk (which stops at the preview's scan). The size comes
/// from the RAF's own directory: the preview's frame, and the size its EXIF
/// states, are the preview's, not the photo's (verified on X-T4, X-T30, X100V,
/// and X-H2 samples from raw.pixls.us, 2026-12-16: EXIF says 4416×2944 for all).
fn raf<R: Read + Seek>(reader: &mut R) -> io::Result<Found> {
    let mut header = [0u8; 16];
    if !read_exact_at(reader, RAF_PREVIEW_AT, &mut header)? {
        return Ok(Found::default());
    }
    let mut found = Found::default();
    let preview = u64::from(be_u32(&header, 0).unwrap_or(0));
    let mut soi = [0u8; 3];
    if preview != 0 && read_exact_at(reader, preview, &mut soi)? && soi == [0xFF, 0xD8, 0xFF] {
        found.block = jpeg_at(reader, preview)?.block;
    }
    let at = RAF_DIRECTORY_AT - RAF_PREVIEW_AT;
    let directory = u64::from(be_u32(&header, at as usize).unwrap_or(0));
    let directory_len = u64::from(be_u32(&header, at as usize + 4).unwrap_or(0)).min(MAX_RAF_DIRECTORY);
    if directory != 0
        && let Some(entries) = read_vec_at(reader, directory, directory_len)?
        && let Some((width, height)) = raf_cropped_size(&entries)
    {
        found.width = Some(width);
        found.height = Some(height);
    }
    Ok(found)
}

/// The cropped size a RAF directory states, as (width, height): a big-endian
/// entry count, then entries of tag, length, and data.
fn raf_cropped_size(directory: &[u8]) -> Option<(i64, i64)> {
    let count = be_u32(directory, 0)?;
    let mut pos = 4;
    for _ in 0..count.min(MAX_STEPS as u32) {
        let tag = be_u16(directory, pos)?;
        let len = usize::from(be_u16(directory, pos + 2)?);
        let data = pos + 4;
        if tag == RAF_CROPPED_SIZE && len >= 4 {
            let height = i64::from(be_u16(directory, data)?);
            let width = i64::from(be_u16(directory, data + 2)?);
            return (width > 0 && height > 0).then_some((width, height));
        }
        pos = data + len;
    }
    None
}

/// Canon CR3: `moov`'s Canon `uuid` box holds `CMT1` (IFD0) and `CMT2` (the EXIF
/// IFD) as separate TIFF blocks. Each parses on its own, so the EXIF IFD's tags
/// come out under IFD0's context, and are looked up by number there.
fn cr3<R: Read + Seek>(reader: &mut R) -> Result<MediaFacts, ReadError> {
    let blocks = cr3_blocks(reader).map_err(ReadError::from_io)?;
    let ifd0 = blocks.ifd0.map(parse_block).transpose()?.flatten();
    let exif_ifd = blocks.exif_ifd.map(parse_block).transpose()?.flatten();
    let field = |tag: Tag| -> Option<&Value> {
        let in_ifd0 = ifd0.as_ref().and_then(|exif| exif.get_field(tag, In::PRIMARY));
        let in_exif_ifd = || {
            (tag.context() == Context::Exif)
                .then(|| {
                    exif_ifd
                        .as_ref()?
                        .get_field(Tag(Context::Tiff, tag.number()), In::PRIMARY)
                })
                .flatten()
        };
        in_ifd0.or_else(in_exif_ifd).map(|field: &Field| &field.value)
    };
    Ok(facts_from(field))
}

/// A CR3's EXIF, each block a TIFF structure of its own.
#[derive(Default)]
struct Cr3Blocks {
    /// `CMT1`: IFD0.
    ifd0: Option<Vec<u8>>,
    /// `CMT2`: the EXIF IFD.
    exif_ifd: Option<Vec<u8>>,
}

/// The `CMT1` and `CMT2` blocks of a CR3.
fn cr3_blocks<R: Read + Seek>(reader: &mut R) -> io::Result<Cr3Blocks> {
    let Some(moov) = find_moov(reader)? else {
        return Ok(Cr3Blocks::default());
    };
    for uuid in children(reader, moov.body, moov.end)?
        .into_iter()
        .filter(|atom| &atom.kind == b"uuid")
    {
        let mut id = [0u8; 16];
        if !read_exact_at(reader, uuid.body, &mut id)? || id != CANON_UUID {
            continue;
        }
        let mut blocks = Cr3Blocks::default();
        for block in children(reader, uuid.body + 16, uuid.end)? {
            let slot = match &block.kind {
                b"CMT1" => &mut blocks.ifd0,
                b"CMT2" => &mut blocks.exif_ifd,
                _ => continue,
            };
            let len = (block.end - block.body).min(MAX_CR3_BLOCK);
            *slot = read_vec_at(reader, block.body, len)?;
        }
        return Ok(blocks);
    }
    Ok(Cr3Blocks::default())
}

/// JPEG XL in its container: the top-level boxes, headers only, past the
/// codestream (`jxlc`, `jxlp`). The `Exif` box holds a four-byte offset to the
/// TIFF header and then the block; `cjxl` stores it Brotli-compressed by default,
/// as a `brob` box whose first four bytes name the box inside (verified on cjxl
/// 0.7 transcoding three camera JPEGs, 2026-12-16).
fn jxl<R: Read + Seek>(reader: &mut R) -> io::Result<Found> {
    let end = file_len(reader)?;
    let mut pos = JXL_SIGNATURE.len() as u64;
    for _ in 0..MAX_STEPS {
        let Some(atom) = atom_at(reader, pos, end)? else {
            break;
        };
        let len = atom.end - atom.body;
        let payload = match &atom.kind {
            b"Exif" if len <= MAX_JXL_EXIF => read_vec_at(reader, atom.body, len)?,
            b"brob" if len <= MAX_JXL_EXIF => {
                let mut inner = [0u8; 4];
                if read_exact_at(reader, atom.body, &mut inner)? && &inner == b"Exif" {
                    read_vec_at(reader, atom.body + 4, len - 4)?.and_then(|packed| brotli(&packed, MAX_JXL_EXIF))
                } else {
                    None
                }
            }
            _ => None,
        };
        if let Some(block) = payload.as_deref().and_then(jxl_exif_block) {
            return Ok(Found {
                block: Some(block.to_vec()),
                ..Found::default()
            });
        }
        pos = atom.end;
    }
    Ok(Found::default())
}

/// The TIFF block in a JPEG XL `Exif` box's payload: past the big-endian offset
/// that leads it.
fn jxl_exif_block(payload: &[u8]) -> Option<&[u8]> {
    let offset = usize::try_from(be_u32(payload, 0)?).ok()?;
    payload
        .get(4usize.checked_add(offset)?..)
        .filter(|block| !block.is_empty())
}

/// `packed` Brotli-decompressed, or `None` when it's broken or would pass `limit`.
fn brotli(packed: &[u8], limit: u64) -> Option<Vec<u8>> {
    let mut out = Vec::new();
    brotli_decompressor::Decompressor::new(packed, 4096)
        .take(limit + 1)
        .read_to_end(&mut out)
        .ok()?;
    (out.len() as u64 <= limit).then_some(out)
}

/// HEIF / HEIC / AVIF: `kamadak-exif`'s own walk, which seeks past `mdat` and
/// reads the `meta` box and the EXIF item.
fn heif<R: Read + Seek>(reader: &mut R) -> Result<MediaFacts, ReadError> {
    reader.seek(SeekFrom::Start(0)).map_err(ReadError::from_io)?;
    let mut buffered = BufReader::new(reader);
    let mut parser = exif::Reader::new();
    parser.continue_on_error(true);
    match parser.read_from_container(&mut buffered).or_else(distill) {
        Ok(exif) => Ok(facts_from_exif(&exif)),
        Err(exif::Error::NotFound(_)) => Ok(MediaFacts::default()),
        Err(error) => Err(exif_error(error)),
    }
}

/// An EXIF block parsed, keeping whatever a damaged block still holds.
fn parse_block(block: Vec<u8>) -> Result<Option<Exif>, ReadError> {
    let mut parser = exif::Reader::new();
    parser.continue_on_error(true);
    match parser.read_raw(block).or_else(distill) {
        Ok(exif) => Ok(Some(exif)),
        Err(exif::Error::NotFound(_)) => Ok(None),
        Err(error) => Err(exif_error(error)),
    }
}

/// A partial parse's fields, its errors logged.
fn distill(error: exif::Error) -> Result<Exif, exif::Error> {
    error.distill_partial_result(|errors| {
        log::debug!(target: "cmdr_media_meta::photo", "EXIF read partly: {errors:?}");
    })
}

/// `kamadak-exif`'s error as ours, keeping a refusal the byte source raised.
fn exif_error(error: exif::Error) -> ReadError {
    match error {
        exif::Error::Io(io) => ReadError::from_io(io),
        other => ReadError::Io(other.to_string()),
    }
}

/// The fields one parsed EXIF holds.
fn facts_from_exif(exif: &Exif) -> MediaFacts {
    facts_from(|tag: Tag| exif.get_field(tag, In::PRIMARY).map(|f| &f.value))
}

/// The fields `field` answers, by tag.
fn facts_from<'a>(field: impl Fn(Tag) -> Option<&'a Value>) -> MediaFacts {
    let text = |tag: Tag| match field(tag)? {
        Value::Ascii(strings) => strings
            .iter()
            .find(|s| !s.is_empty())
            .map(|s| String::from_utf8_lossy(s).into_owned()),
        _ => None,
    };
    let uint = |tag: Tag| field(tag)?.get_uint(0).map(i64::from).filter(|n| *n > 0);
    let date = |tag: Tag| match field(tag)? {
        Value::Ascii(strings) => parse_date(strings.first()?),
        _ => None,
    };
    let focal_mm = match field(Tag::FocalLength) {
        Some(Value::Rational(values)) => values
            .first()
            .map(|r| r.to_f64())
            .filter(|mm| mm.is_finite() && *mm > 0.0 && *mm < 1e6)
            .map(|mm| mm.round() as i64),
        _ => None,
    };
    // IFD0's size is the photo's unless it's marked a preview (DNG, NEF).
    let full_size_ifd0 = field(NEW_SUBFILE_TYPE)
        .and_then(|v| v.get_uint(0))
        .is_none_or(|t| t == 0);
    let ifd0_size = |tag: Tag| if full_size_ifd0 { uint(tag) } else { None };
    MediaFacts {
        taken: date(Tag::DateTimeOriginal)
            .or_else(|| date(Tag::DateTimeDigitized))
            .or_else(|| date(Tag::DateTime)),
        make: text(Tag::Make),
        model: text(Tag::Model),
        lens: text(Tag::LensModel),
        iso: uint(Tag::PhotographicSensitivity),
        focal_mm,
        width: uint(Tag::PixelXDimension).or_else(|| ifd0_size(Tag::ImageWidth)),
        height: uint(Tag::PixelYDimension).or_else(|| ifd0_size(Tag::ImageLength)),
        orientation: uint(Tag::Orientation).filter(|o| (1..=8).contains(o)),
        exposure_time: ratio(field(Tag::ExposureTime)),
        f_number: ratio(field(Tag::FNumber)),
        focal_length: ratio(field(Tag::FocalLength)),
        gps: gps(&field),
        ..MediaFacts::default()
    }
}

/// A rational field's first value, when it's a real number above zero.
fn ratio(value: Option<&Value>) -> Option<Ratio> {
    match value? {
        Value::Rational(values) => values.first().filter(|r| r.num != 0 && r.denom != 0).map(|r| Ratio {
            num: r.num,
            denom: r.denom,
        }),
        _ => None,
    }
}

/// Both coordinates, or nothing: one alone is not a place. Each is degrees,
/// minutes, and seconds as three rationals, signed by its `Ref` (`S` and `W`
/// negative; a missing `Ref` reads as north or east, as EXIF readers do). A zero
/// denominator or a value past the pole or the antimeridian drops it.
fn gps<'a>(field: &impl Fn(Tag) -> Option<&'a Value>) -> Option<GpsPosition> {
    let latitude_e6 = coordinate(field, Tag::GPSLatitude, Tag::GPSLatitudeRef, b'S', 90.0)?;
    let longitude_e6 = coordinate(field, Tag::GPSLongitude, Tag::GPSLongitudeRef, b'W', 180.0)?;
    Some(GpsPosition {
        latitude_e6,
        longitude_e6,
    })
}

/// One coordinate in micro-degrees.
fn coordinate<'a>(
    field: &impl Fn(Tag) -> Option<&'a Value>,
    tag: Tag,
    ref_tag: Tag,
    negative_ref: u8,
    limit: f64,
) -> Option<i64> {
    let Value::Rational(dms) = field(tag)? else {
        return None;
    };
    let [degrees, minutes, seconds] = dms.get(..3)? else {
        return None;
    };
    let magnitude = degrees.to_f64() + minutes.to_f64() / 60.0 + seconds.to_f64() / 3600.0;
    let negative = match field(ref_tag) {
        Some(Value::Ascii(strings)) => strings
            .first()
            .and_then(|r| r.iter().find(|b| !b.is_ascii_whitespace() && **b != 0))
            .is_some_and(|b| b.eq_ignore_ascii_case(&negative_ref)),
        _ => false,
    };
    let value = if negative { -magnitude } else { magnitude };
    (value.is_finite() && value.abs() <= limit).then(|| (value * 1e6).round() as i64)
}

/// EXIF's `2026:07:14 09:05:30`, the camera's wall-clock time. A blank or
/// impossible date (`0000:00:00`) is absent.
fn parse_date(ascii: &[u8]) -> Option<DateTime> {
    let parsed = exif::DateTime::from_ascii(ascii).ok()?;
    DateTime::new(
        i16::try_from(parsed.year).ok()?,
        i8::try_from(parsed.month).ok()?,
        i8::try_from(parsed.day).ok()?,
        i8::try_from(parsed.hour).ok()?,
        i8::try_from(parsed.minute).ok()?,
        i8::try_from(parsed.second.min(59)).ok()?,
        0,
    )
    .ok()
}

/// The container signatures above, asked before a read (`photo_mime`).
#[path = "photo_sniff.rs"]
pub(crate) mod sniff;
