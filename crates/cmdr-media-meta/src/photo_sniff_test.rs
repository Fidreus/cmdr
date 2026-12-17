//! `photo_mime` against `read_photo`: every container the sniff names is one the
//! reader reads, so a caller that trusts the sniff never gets `NotSupported`.

use std::io::Cursor;

use exif::{Field, In, Tag, Value};

use crate::photo::read_photo;
use crate::photo::sniff::{PHOTO_HEAD_LEN, photo_mime};
use crate::test_fixtures::{concat, exif_cr3, exif_jpeg, exif_jxl, exif_raf, exif_tiff, ftyp};
use crate::types::ReadError;

fn model(name: &str) -> Field {
    Field {
        tag: Tag::Model,
        ifd_num: In::PRIMARY,
        value: Value::Ascii(vec![name.as_bytes().to_vec()]),
    }
}

fn with_magic(mut tiff: Vec<u8>, magic: &[u8; 4]) -> Vec<u8> {
    tiff[..4].copy_from_slice(magic);
    tiff
}

#[test]
fn every_container_the_sniff_names_is_one_read_photo_reads() {
    let shot = [model("Test Camera")];
    let tiff = exif_tiff(&shot);
    for (bytes, mime) in [
        (exif_jpeg(&shot), "image/jpeg"),
        (tiff.clone(), "image/tiff"),
        (with_magic(tiff.clone(), b"MMOR"), "image/x-olympus-orf"),
        (with_magic(tiff.clone(), b"IIRO"), "image/x-olympus-orf"),
        (with_magic(tiff, b"IIU\0"), "image/x-panasonic-rw2"),
        (exif_raf(&shot), "image/x-fuji-raf"),
        (exif_cr3(&shot, &shot), "image/x-canon-cr3"),
        (exif_jxl(&shot), "image/jxl"),
        (vec![0xFF, 0x0A, 0x55], "image/jxl"),
        (concat(&[b"\x89PNG\r\n\x1a\n", &[0; 8]]), "image/png"),
        (concat(&[b"RIFF\0\0\0\0WEBP", &[0; 8]]), "image/webp"),
        (ftyp(b"avif"), "image/avif"),
        (ftyp(b"heic"), "image/heic"),
    ] {
        let head = &bytes[..bytes.len().min(PHOTO_HEAD_LEN)];
        assert_eq!(photo_mime(head), Some(mime), "{mime}");
        let read = read_photo(&mut Cursor::new(&bytes));
        assert!(!matches!(read, Err(ReadError::NotSupported)), "{mime}: {read:?}");
    }
}

#[test]
fn a_movie_text_or_a_short_head_is_no_photo() {
    for head in [
        ftyp(b"isom"),
        ftyp(b"qt  "),
        b"plain words\n".to_vec(),
        b"\0\0\0\x18ftyp".to_vec(),
        Vec::new(),
    ] {
        assert_eq!(photo_mime(&head), None, "{head:?}");
    }
}
