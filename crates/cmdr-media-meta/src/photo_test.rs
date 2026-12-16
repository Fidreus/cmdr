//! Photos: EXIF located by our own container walks (JPEG, PNG, WebP, TIFF and
//! its RAW cousins) and read by `kamadak-exif`, with the container's own size as
//! the fallback. HEIF rides `kamadak-exif`'s own container code and its tests:
//! its writer makes TIFF blocks, not ISO-BMFF boxes.

use std::io::Cursor;

use exif::experimental::Writer;
use exif::{Context, Field, In, Rational, Tag, Value};

use crate::photo::read_photo;
use crate::test_fixtures::{CountingReader, at, atom, concat, ftyp};
use crate::types::{GpsPosition, MediaFacts, Ratio, ReadError};

// ── Fixtures ──────────────────────────────────────────────────────────────────

fn ascii(tag: Tag, text: &str) -> Field {
    Field {
        tag,
        ifd_num: In::PRIMARY,
        value: Value::Ascii(vec![text.as_bytes().to_vec()]),
    }
}

fn rational(tag: Tag, num: u32, denom: u32) -> Field {
    Field {
        tag,
        ifd_num: In::PRIMARY,
        value: Value::Rational(vec![Rational { num, denom }]),
    }
}

fn short(tag: Tag, n: u16) -> Field {
    Field {
        tag,
        ifd_num: In::PRIMARY,
        value: Value::Short(vec![n]),
    }
}

fn long(tag: Tag, n: u32) -> Field {
    Field {
        tag,
        ifd_num: In::PRIMARY,
        value: Value::Long(vec![n]),
    }
}

/// An EXIF block (a big-endian TIFF structure) holding `fields`, as a camera
/// embeds it.
fn exif_block(fields: &[Field]) -> Vec<u8> {
    exif_block_in(fields, false)
}

fn exif_block_in(fields: &[Field], little_endian: bool) -> Vec<u8> {
    let mut writer = Writer::new();
    for field in fields {
        writer.push_field(field);
    }
    let mut buf = Cursor::new(Vec::new());
    writer.write(&mut buf, little_endian).unwrap();
    buf.into_inner()
}

fn iphone_shot() -> Vec<Field> {
    vec![
        ascii(Tag::Make, "Apple"),
        ascii(Tag::Model, "iPhone 15 Pro"),
        short(Tag::Orientation, 6),
        ascii(Tag::DateTime, "2026:07:15 10:00:00"),
        ascii(Tag::DateTimeDigitized, "2026:07:14 09:05:31"),
        ascii(Tag::DateTimeOriginal, "2026:07:14 09:05:30"),
        ascii(Tag::LensModel, "iPhone 15 Pro back triple camera 6.765mm f/1.78"),
        short(Tag::PhotographicSensitivity, 64),
        rational(Tag::FocalLength, 6765, 1000),
        long(Tag::PixelXDimension, 4032),
        long(Tag::PixelYDimension, 3024),
    ]
}

fn segment(marker: u8, payload: &[u8]) -> Vec<u8> {
    let len = u16::try_from(payload.len() + 2).unwrap();
    concat(&[&[0xFF, marker], &len.to_be_bytes(), payload])
}

/// A baseline frame header: precision, height, width, one component.
fn sof(width: u16, height: u16) -> Vec<u8> {
    segment(
        0xC0,
        &concat(&[&[8], &height.to_be_bytes(), &width.to_be_bytes(), &[1, 1, 0x11, 0]]),
    )
}

/// SOI, `segments`, a scan of `scan_len` bytes, EOI.
fn jpeg(segments: &[Vec<u8>], scan_len: usize) -> Vec<u8> {
    let mut bytes = vec![0xFF, 0xD8];
    for s in segments {
        bytes.extend(s);
    }
    bytes.extend(segment(0xDA, &[1, 1, 0, 0, 63, 0]));
    bytes.extend(vec![0x55; scan_len]);
    bytes.extend([0xFF, 0xD9]);
    bytes
}

fn app1_exif(fields: &[Field]) -> Vec<u8> {
    segment(0xE1, &concat(&[b"Exif\0\0", &exif_block(fields)]))
}

fn png_chunk(kind: &[u8; 4], data: &[u8]) -> Vec<u8> {
    concat(&[&(data.len() as u32).to_be_bytes(), kind, data, &[0; 4]])
}

fn png(chunks: &[Vec<u8>]) -> Vec<u8> {
    let mut bytes = b"\x89PNG\r\n\x1a\n".to_vec();
    for c in chunks {
        bytes.extend(c);
    }
    bytes
}

fn ihdr(width: u32, height: u32) -> Vec<u8> {
    png_chunk(
        b"IHDR",
        &concat(&[&width.to_be_bytes(), &height.to_be_bytes(), &[8, 6, 0, 0, 0]]),
    )
}

fn riff_chunk(kind: &[u8; 4], data: &[u8]) -> Vec<u8> {
    let mut chunk = concat(&[kind, &(data.len() as u32).to_le_bytes(), data]);
    if data.len() % 2 == 1 {
        chunk.push(0);
    }
    chunk
}

fn webp(chunks: &[Vec<u8>]) -> Vec<u8> {
    let body = concat(&[b"WEBP", &chunks.concat()]);
    concat(&[b"RIFF", &(body.len() as u32).to_le_bytes(), &body])
}

/// VP8X: flags, reserved, then canvas width − 1 and height − 1, 24-bit.
fn vp8x(width: u32, height: u32) -> Vec<u8> {
    let w = (width - 1).to_le_bytes();
    let h = (height - 1).to_le_bytes();
    riff_chunk(b"VP8X", &[0x08, 0, 0, 0, w[0], w[1], w[2], h[0], h[1], h[2]])
}

fn read(bytes: Vec<u8>) -> Result<MediaFacts, ReadError> {
    read_photo(&mut Cursor::new(bytes))
}

// ── Tests ─────────────────────────────────────────────────────────────────────

#[test]
fn a_jpeg_gives_every_exif_field() {
    let facts = read(jpeg(&[app1_exif(&iphone_shot()), sof(4032, 3024)], 100)).unwrap();
    assert_eq!(facts.taken, Some(at(2026, 7, 14, 9, 5, 30)), "DateTimeOriginal wins");
    assert_eq!(facts.make.as_deref(), Some("Apple"));
    assert_eq!(facts.model.as_deref(), Some("iPhone 15 Pro"));
    assert_eq!(
        facts.lens.as_deref(),
        Some("iPhone 15 Pro back triple camera 6.765mm f/1.78")
    );
    assert_eq!(facts.iso, Some(64));
    assert_eq!(facts.focal_mm, Some(7), "6.765 mm rounds to 7");
    assert_eq!((facts.width, facts.height), (Some(4032), Some(3024)));
    assert_eq!(facts.orientation, Some(6));
    assert_eq!(facts.title, None);
}

#[test]
fn the_date_falls_back_to_digitized_then_modified() {
    let digitized = [
        ascii(Tag::DateTimeDigitized, "2026:07:14 09:05:31"),
        ascii(Tag::DateTime, "2026:07:15 10:00:00"),
    ];
    assert_eq!(
        read(jpeg(&[app1_exif(&digitized)], 0)).unwrap().taken,
        Some(at(2026, 7, 14, 9, 5, 31))
    );
    let modified = [ascii(Tag::DateTime, "2026:07:15 10:00:00")];
    assert_eq!(
        read(jpeg(&[app1_exif(&modified)], 0)).unwrap().taken,
        Some(at(2026, 7, 15, 10, 0, 0))
    );
}

#[test]
fn blank_and_zero_dates_are_absent() {
    for blank in ["    :  :     :  :  ", "0000:00:00 00:00:00", "2026:13:45 25:61:00", ""] {
        let fields = [ascii(Tag::DateTimeOriginal, blank), ascii(Tag::Make, "Canon")];
        let facts = read(jpeg(&[app1_exif(&fields)], 0)).unwrap();
        assert_eq!(facts.taken, None, "{blank:?}");
        assert_eq!(facts.make.as_deref(), Some("Canon"));
    }
}

#[test]
fn out_of_range_numbers_are_absent() {
    let fields = [
        short(Tag::Orientation, 9),
        rational(Tag::FocalLength, 50, 0),
        short(Tag::PhotographicSensitivity, 0),
    ];
    let facts = read(jpeg(&[app1_exif(&fields)], 0)).unwrap();
    assert_eq!((facts.orientation, facts.focal_mm, facts.iso), (None, None, None));
}

fn rationals(tag: Tag, pairs: &[(u32, u32)]) -> Field {
    Field {
        tag,
        ifd_num: In::PRIMARY,
        value: Value::Rational(pairs.iter().map(|&(num, denom)| Rational { num, denom }).collect()),
    }
}

/// Exposure, aperture, focal length, and a position at 59° 20' 45.31" N, 18° 3' 55.2" E,
/// with `lat_ref` and `long_ref` as the hemisphere refs.
fn exposure_and_place(lat_ref: &str, long_ref: &str) -> Vec<Field> {
    vec![
        rational(Tag::ExposureTime, 1, 250),
        rational(Tag::FNumber, 28, 10),
        rational(Tag::FocalLength, 6765, 1000),
        ascii(Tag::GPSLatitudeRef, lat_ref),
        rationals(Tag::GPSLatitude, &[(59, 1), (20, 1), (4531, 100)]),
        ascii(Tag::GPSLongitudeRef, long_ref),
        rationals(Tag::GPSLongitude, &[(18, 1), (3, 1), (552, 10)]),
    ]
}

#[test]
fn exposure_aperture_focal_length_and_position_are_kept_as_written() {
    let facts = read(jpeg(&[app1_exif(&exposure_and_place("N", "E"))], 0)).unwrap();
    assert_eq!(facts.exposure_time, Some(Ratio { num: 1, denom: 250 }));
    assert_eq!(facts.f_number, Some(Ratio { num: 28, denom: 10 }));
    assert_eq!(facts.focal_length, Some(Ratio { num: 6765, denom: 1000 }));
    assert_eq!(facts.focal_mm, Some(7), "the rounded field stays as it was");
    assert_eq!(
        facts.gps,
        Some(GpsPosition {
            latitude_e6: 59_345_919,
            longitude_e6: 18_065_333,
        })
    );
}

#[test]
fn south_and_west_positions_are_negative() {
    let facts = read(jpeg(&[app1_exif(&exposure_and_place("S", "w"))], 0)).unwrap();
    assert_eq!(
        facts.gps,
        Some(GpsPosition {
            latitude_e6: -59_345_919,
            longitude_e6: -18_065_333,
        })
    );
}

#[test]
fn a_lone_coordinate_a_zero_denominator_or_an_impossible_place_is_no_position() {
    let lone = [rationals(Tag::GPSLatitude, &[(59, 1), (20, 1), (4531, 100)])];
    assert_eq!(read(jpeg(&[app1_exif(&lone)], 0)).unwrap().gps, None);
    let zero = [
        rationals(Tag::GPSLatitude, &[(59, 0), (20, 1), (4531, 100)]),
        rationals(Tag::GPSLongitude, &[(18, 1), (3, 1), (552, 10)]),
    ];
    assert_eq!(read(jpeg(&[app1_exif(&zero)], 0)).unwrap().gps, None);
    let past_the_pole = [
        rationals(Tag::GPSLatitude, &[(91, 1), (0, 1), (0, 1)]),
        rationals(Tag::GPSLongitude, &[(18, 1), (3, 1), (552, 10)]),
    ];
    assert_eq!(read(jpeg(&[app1_exif(&past_the_pole)], 0)).unwrap().gps, None);
    let short_triplet = [
        rationals(Tag::GPSLatitude, &[(59, 1), (20, 1)]),
        rationals(Tag::GPSLongitude, &[(18, 1), (3, 1), (552, 10)]),
    ];
    assert_eq!(read(jpeg(&[app1_exif(&short_triplet)], 0)).unwrap().gps, None);
}

#[test]
fn a_zero_exposure_aperture_or_focal_length_is_absent() {
    let fields = [
        rational(Tag::ExposureTime, 0, 1),
        rational(Tag::FNumber, 28, 0),
        rational(Tag::FocalLength, 0, 1),
    ];
    let facts = read(jpeg(&[app1_exif(&fields)], 0)).unwrap();
    assert_eq!(
        (facts.exposure_time, facts.f_number, facts.focal_length),
        (None, None, None)
    );
}

#[test]
fn a_jpeg_without_exif_still_has_its_size_and_never_reads_the_scan() {
    let (mut reader, read) = CountingReader::new(jpeg(&[segment(0xE0, b"JFIF\0\x01\x02"), sof(1920, 1080)], 2_000_000));
    let facts = read_photo(&mut reader).unwrap();
    assert_eq!((facts.width, facts.height), (Some(1920), Some(1080)));
    assert_eq!(facts.taken, None);
    assert!(read.get() < 4096, "read {} bytes; the scan was read", read.get());
}

#[test]
fn the_frame_size_beats_a_stale_exif_size() {
    let facts = read(jpeg(&[app1_exif(&iphone_shot()), sof(2000, 1500)], 0)).unwrap();
    assert_eq!(
        (facts.width, facts.height),
        (Some(2000), Some(1500)),
        "a crop kept the old EXIF size"
    );
}

#[test]
fn a_png_with_an_exif_chunk() {
    let bytes = png(&[
        ihdr(800, 600),
        png_chunk(
            b"eXIf",
            &exif_block(&[ascii(Tag::DateTimeOriginal, "2025:01:02 03:04:05")]),
        ),
        png_chunk(b"IDAT", &[0; 64]),
        png_chunk(b"IEND", &[]),
    ]);
    let facts = read(bytes).unwrap();
    assert_eq!(facts.taken, Some(at(2025, 1, 2, 3, 4, 5)));
    assert_eq!((facts.width, facts.height), (Some(800), Some(600)));
}

#[test]
fn a_png_walk_stops_at_the_image_data() {
    let mut chunks = vec![ihdr(10, 10)];
    for _ in 0..2000 {
        chunks.push(png_chunk(b"IDAT", &[0x55; 8192]));
    }
    let (mut reader, read) = CountingReader::new(png(&chunks));
    assert_eq!(read_photo(&mut reader).unwrap().width, Some(10));
    assert!(read.get() < 4096, "read {} bytes", read.get());
}

#[test]
fn a_webp_with_an_exif_chunk() {
    let block = exif_block(&[ascii(Tag::Model, "Pixel 9")]);
    for payload in [block.clone(), concat(&[b"Exif\0\0", &block])] {
        let bytes = webp(&[
            vp8x(1024, 768),
            riff_chunk(b"VP8 ", &[0; 101]),
            riff_chunk(b"EXIF", &payload),
        ]);
        let facts = read(bytes).unwrap();
        assert_eq!(facts.model.as_deref(), Some("Pixel 9"));
        assert_eq!((facts.width, facts.height), (Some(1024), Some(768)));
    }
}

#[test]
fn a_tiff_raw_reads_its_head_only() {
    let mut bytes = exif_block(&iphone_shot());
    bytes.extend(vec![0x55; 3 * 1024 * 1024]);
    let (mut reader, read) = CountingReader::new(bytes);
    let facts = read_photo(&mut reader).unwrap();
    assert_eq!(facts.taken, Some(at(2026, 7, 14, 9, 5, 30)));
    assert!(
        read.get() < 300 * 1024,
        "read {} bytes; the raw data was read",
        read.get()
    );
}

#[test]
fn olympus_and_panasonic_raw_signatures_read_as_tiff() {
    let little = exif_block_in(&[ascii(Tag::Make, "OLYMPUS")], true);
    let big = exif_block_in(&[ascii(Tag::Make, "OLYMPUS")], false);
    for (mut block, magic) in [
        (little.clone(), b"RO"),
        (little.clone(), b"SR"),
        (little, b"U\0"),
        (big, b"OR"),
    ] {
        block[2..4].copy_from_slice(magic);
        assert_eq!(read(block).unwrap().make.as_deref(), Some("OLYMPUS"), "{magic:?}");
    }
}

#[test]
fn exif_dates_read_as_the_cameras_wall_clock() {
    let cells = [
        ("2026:07:14 09:05:30", Some(at(2026, 7, 14, 9, 5, 30))),
        ("2024:02:29 23:59:59", Some(at(2024, 2, 29, 23, 59, 59))),
        ("2026:07:14 09:05:60", Some(at(2026, 7, 14, 9, 5, 59))),
        ("1900:01:01 00:00:00", Some(at(1900, 1, 1, 0, 0, 0))),
        ("2025:02:29 09:05:30", None),
        ("2026:07:14 24:00:00", None),
    ];
    for (written, expected) in cells {
        let fields = [ascii(Tag::DateTimeOriginal, written)];
        let facts = read(jpeg(&[app1_exif(&fields)], 0)).unwrap();
        assert_eq!(facts.taken, expected, "{written:?}");
    }
}

#[test]
fn unknown_content_is_not_supported() {
    assert_eq!(read(b"GIF89a....".to_vec()), Err(ReadError::NotSupported));
    assert_eq!(read(Vec::new()), Err(ReadError::NotSupported));
}

#[test]
fn every_truncation_reads_without_panicking() {
    let wholes = [
        jpeg(&[app1_exif(&iphone_shot()), sof(4032, 3024)], 32),
        png(&[ihdr(8, 8), png_chunk(b"eXIf", &exif_block(&iphone_shot()))]),
        webp(&[vp8x(8, 8), riff_chunk(b"EXIF", &exif_block(&iphone_shot()))]),
        exif_block(&iphone_shot()),
    ];
    for whole in wholes {
        for len in 0..whole.len() {
            let _ = read(whole[..len].to_vec());
        }
    }
}

#[test]
fn hostile_lengths_end_the_walk() {
    // A segment length below its own two bytes, a PNG chunk claiming 4 GB, a
    // RIFF chunk claiming more than the file.
    let short_segment = concat(&[&[0xFF, 0xD8, 0xFF, 0xE1, 0x00, 0x01], &[0; 16]]);
    let huge_chunk = png(&[concat(&[&u32::MAX.to_be_bytes(), b"eXIf", &[0; 16]])]);
    let riff_overflow = webp(&[concat(&[b"EXIF", &u32::MAX.to_le_bytes(), &[0; 16]])]);
    for bytes in [short_segment, huge_chunk, riff_overflow] {
        let facts = read(bytes);
        assert!(matches!(facts, Ok(ref f) if f.taken.is_none()), "{facts:?}");
    }
}

// ── Canon CR3 and Fuji RAF ────────────────────────────────────────────────────

/// A Fuji RAF: the fixed header with its preview's offset and length at byte 84,
/// the JPEG preview, then `raw_len` bytes standing in for the sensor data.
fn raf(preview: &[u8], raw_len: usize) -> Vec<u8> {
    let preview_at: u32 = 148;
    let len = |bytes: &[u8]| u32::try_from(bytes.len()).unwrap();
    // The RAF directory: a count, then tag, length, data. 0x0110 is a decoy
    // before the cropped size (0x0111: height, then width).
    let directory = concat(&[
        &2u32.to_be_bytes(),
        &[0x01, 0x10, 0, 4, 0, 13, 0, 6],
        &[0x01, 0x11, 0, 4],
        &4160u16.to_be_bytes(),
        &6240u16.to_be_bytes(),
    ]);
    let directory_at = preview_at + len(preview);
    let mut header = b"FUJIFILMCCD-RAW 0201FF383501".to_vec();
    header.resize(84, 0);
    header.extend(preview_at.to_be_bytes());
    header.extend(len(preview).to_be_bytes());
    header.extend(directory_at.to_be_bytes());
    header.extend(len(&directory).to_be_bytes());
    header.resize(preview_at as usize, 0);
    concat(&[&header, preview, &directory, &vec![0x55; raw_len]])
}

/// The EXIF IFD's fields as CR3's `CMT2` holds them: a TIFF of their own, so
/// they sit in its IFD0.
fn as_ifd0(fields: &[Field]) -> Vec<Field> {
    fields
        .iter()
        .map(|field| Field {
            tag: Tag(Context::Tiff, field.tag.number()),
            ..field.clone()
        })
        .collect()
}

const CANON_UUID: [u8; 16] = [
    0x85, 0xC0, 0xB6, 0x87, 0x82, 0x0F, 0x11, 0xE0, 0x81, 0x11, 0xF4, 0xCE, 0x46, 0x2B, 0x6A, 0x48,
];

/// A Canon CR3: `ftyp crx`, `moov` with Canon's `uuid` box (`CMT1` IFD0,
/// `CMT2` EXIF IFD), then `mdat` of `raw_len` bytes.
fn cr3(ifd0: &[Field], exif_ifd: &[Field], raw_len: usize) -> Vec<u8> {
    let canon = atom(
        b"uuid",
        &concat(&[
            &CANON_UUID,
            &atom(b"CMTx", b"not a block we read"),
            &atom(b"CMT1", &exif_block_in(ifd0, true)),
            &atom(b"CMT2", &exif_block_in(&as_ifd0(exif_ifd), true)),
        ]),
    );
    let other_uuid = atom(b"uuid", &[0xAB; 24]);
    concat(&[
        &ftyp(b"crx "),
        &atom(b"moov", &concat(&[&other_uuid, &canon])),
        &atom(b"mdat", &vec![0x55; raw_len]),
    ])
}

fn fuji_shot() -> Vec<Field> {
    vec![
        ascii(Tag::Make, "FUJIFILM"),
        ascii(Tag::Model, "X-T4"),
        ascii(Tag::DateTimeOriginal, "2020:05:08 11:18:35"),
        short(Tag::PhotographicSensitivity, 160),
        // What Fuji's preview EXIF really says: the preview's size, not the photo's.
        long(Tag::PixelXDimension, 4416),
        long(Tag::PixelYDimension, 2944),
    ]
}

#[test]
fn a_raf_reads_its_previews_exif_and_never_the_sensor_data() {
    let preview = jpeg(&[app1_exif(&fuji_shot()), sof(1920, 1280)], 600 * 1024);
    let (mut reader, read) = CountingReader::new(raf(&preview, 3 * 1024 * 1024));
    let facts = read_photo(&mut reader).unwrap();
    assert_eq!(facts.taken, Some(at(2020, 5, 8, 11, 18, 35)));
    assert_eq!(facts.model.as_deref(), Some("X-T4"));
    assert_eq!(facts.iso, Some(160));
    // Neither the preview's frame nor its EXIF: the RAF directory's cropped size.
    assert_eq!((facts.width, facts.height), (Some(6240), Some(4160)));
    assert!(
        read.get() < 64 * 1024,
        "read {} bytes; the preview's scan or the raw data was read",
        read.get()
    );
}

#[test]
fn a_raf_whose_offsets_point_nowhere_has_no_fields() {
    let mut bytes = raf(&jpeg(&[app1_exif(&fuji_shot())], 16), 1024);
    bytes[84..88].copy_from_slice(&u32::MAX.to_be_bytes());
    bytes[92..96].copy_from_slice(&u32::MAX.to_be_bytes());
    assert_eq!(read(bytes), Ok(MediaFacts::default()));
}

#[test]
fn a_cr3_reads_its_canon_blocks_and_never_the_media_data() {
    let ifd0 = [
        ascii(Tag::Make, "Canon"),
        ascii(Tag::Model, "Canon EOS R6"),
        short(Tag::Orientation, 1),
        long(Tag::ImageWidth, 5472),
        long(Tag::ImageLength, 3648),
    ];
    let exif_ifd = [
        ascii(Tag::DateTimeOriginal, "2021:05:12 12:21:21"),
        short(Tag::PhotographicSensitivity, 100),
        rational(Tag::FocalLength, 50, 1),
        ascii(Tag::LensModel, "RF50mm F1.8 STM"),
    ];
    let (mut reader, read) = CountingReader::new(cr3(&ifd0, &exif_ifd, 3 * 1024 * 1024));
    let facts = read_photo(&mut reader).unwrap();
    assert_eq!(facts.taken, Some(at(2021, 5, 12, 12, 21, 21)));
    assert_eq!(facts.make.as_deref(), Some("Canon"));
    assert_eq!(facts.model.as_deref(), Some("Canon EOS R6"));
    assert_eq!(facts.lens.as_deref(), Some("RF50mm F1.8 STM"));
    assert_eq!(facts.iso, Some(100));
    assert_eq!(facts.focal_mm, Some(50));
    assert_eq!((facts.width, facts.height), (Some(5472), Some(3648)));
    assert!(read.get() < 64 * 1024, "read {} bytes; mdat was read", read.get());
}

#[test]
fn a_cr3_without_canons_box_has_no_fields() {
    let bytes = concat(&[&ftyp(b"crx "), &atom(b"moov", &atom(b"uuid", &[0xAB; 24]))]);
    assert_eq!(read(bytes), Ok(MediaFacts::default()));
}

// ── JPEG XL ───────────────────────────────────────────────────────────────────

const JXL_SIGNATURE: &[u8; 12] = b"\0\0\0\x0cJXL \r\n\x87\n";

/// An `Exif` box's payload: the four-byte offset to the TIFF header, then the block.
fn jxl_exif_payload(fields: &[Field]) -> Vec<u8> {
    concat(&[&0u32.to_be_bytes(), &exif_block(fields)])
}

fn brotli_packed(plain: &[u8]) -> Vec<u8> {
    use std::io::Write;
    let mut encoder = compcol::io::EncoderWriter::new(Vec::new(), compcol::brotli::Encoder::new());
    encoder.write_all(plain).unwrap();
    encoder.finish().unwrap()
}

/// A JPEG XL container: signature, `ftyp jxl `, `boxes`, then a codestream of
/// `codestream_len` bytes.
fn jxl(boxes: &[Vec<u8>], codestream_len: usize) -> Vec<u8> {
    concat(&[
        JXL_SIGNATURE,
        &atom(b"ftyp", b"jxl \0\0\0\0jxl "),
        &atom(b"jxlp", &[0, 0, 0, 0, 0xFF, 0x0A]),
        &boxes.concat(),
        &atom(b"jxlp", &vec![0x55; codestream_len]),
    ])
}

#[test]
fn a_jxl_reads_its_exif_box_and_never_the_codestream() {
    let bytes = jxl(&[atom(b"Exif", &jxl_exif_payload(&iphone_shot()))], 3 * 1024 * 1024);
    let (mut reader, read) = CountingReader::new(bytes);
    let facts = read_photo(&mut reader).unwrap();
    assert_eq!(facts.taken, Some(at(2026, 7, 14, 9, 5, 30)));
    assert_eq!(facts.model.as_deref(), Some("iPhone 15 Pro"));
    assert!(
        read.get() < 64 * 1024,
        "read {} bytes; the codestream was read",
        read.get()
    );
}

#[test]
fn a_jxl_reads_brotli_compressed_exif_as_cjxl_writes_it() {
    let packed = brotli_packed(&jxl_exif_payload(&iphone_shot()));
    let xmp = atom(b"brob", &concat(&[b"xml ", &brotli_packed(b"<x:xmpmeta/>")]));
    let exif = atom(b"brob", &concat(&[b"Exif", &packed]));
    let facts = read(jxl(&[xmp, exif], 1024)).unwrap();
    assert_eq!(facts.taken, Some(at(2026, 7, 14, 9, 5, 30)));
    assert_eq!(
        facts.lens.as_deref(),
        Some("iPhone 15 Pro back triple camera 6.765mm f/1.78")
    );
}

#[test]
fn a_jxl_finds_exif_after_its_codestream_by_box_headers_alone() {
    let bytes = concat(&[
        &jxl(&[], 3 * 1024 * 1024),
        &atom(b"Exif", &jxl_exif_payload(&iphone_shot())),
    ]);
    let (mut reader, read) = CountingReader::new(bytes);
    assert_eq!(read_photo(&mut reader).unwrap().model.as_deref(), Some("iPhone 15 Pro"));
    assert!(
        read.get() < 64 * 1024,
        "read {} bytes; the codestream was read",
        read.get()
    );
}

#[test]
fn a_bare_jxl_codestream_is_a_photo_without_fields() {
    assert_eq!(read(concat(&[b"\xff\x0a", &[0x55; 64]])), Ok(MediaFacts::default()));
}

#[test]
fn a_jxl_whose_exif_unpacks_past_the_cap_has_no_fields() {
    // Real EXIF, then two MiB of zeros that pack to a few bytes: a Brotli bomb,
    // stopped at the cap though the block it starts with is valid.
    let bomb = concat(&[&jxl_exif_payload(&iphone_shot()), &vec![0u8; 2 * 1024 * 1024]]);
    let exif = atom(b"brob", &concat(&[b"Exif", &brotli_packed(&bomb)]));
    assert_eq!(read(jxl(&[exif], 16)), Ok(MediaFacts::default()));
}

#[test]
fn a_jxl_exif_offset_past_its_box_has_no_fields() {
    let payload = concat(&[&u32::MAX.to_be_bytes(), &exif_block(&iphone_shot())]);
    assert_eq!(read(jxl(&[atom(b"Exif", &payload)], 16)), Ok(MediaFacts::default()));
}
