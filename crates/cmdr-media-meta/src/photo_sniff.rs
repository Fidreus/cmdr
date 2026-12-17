//! A photo's container, by its first bytes: the same signatures `read_photo`
//! dispatches on (a child of `photo.rs`, so it reads that file's constants), for a
//! caller that has to know a file is a photo before reading it. `inspect_file`
//! asks it for the containers the viewer doesn't render (CR3, RAF, ORF, RW2,
//! AVIF, JPEG XL), so a loose RAW is an image row and never `binary`.

use super::{CR3_BRAND, JXL_CODESTREAM, JXL_SIGNATURE, PNG_SIGNATURE, RAF_SIGNATURE, tiff_signature};

/// How many leading bytes [`photo_mime`] looks at.
pub const PHOTO_HEAD_LEN: usize = 16;

/// The MIME type of the photo `head` starts, when it's a container `read_photo`
/// reads, else `None`. Stricter than `read_photo` on ISO-BMFF: only HEIF, AVIF,
/// and CR3 brands count, so an MP4 or a MOV is no photo.
pub fn photo_mime(head: &[u8]) -> Option<&'static str> {
    if head.starts_with(&[0xFF, 0xD8, 0xFF]) {
        return Some("image/jpeg");
    }
    if head.starts_with(PNG_SIGNATURE) {
        return Some("image/png");
    }
    if head.get(..4) == Some(b"RIFF") && head.get(8..12) == Some(b"WEBP") {
        return Some("image/webp");
    }
    if tiff_signature(head).is_some() {
        return Some(match head.get(..4) {
            Some(b"IIRO" | b"IISR" | b"MMOR") => "image/x-olympus-orf",
            Some(b"IIU\0") => "image/x-panasonic-rw2",
            _ => "image/tiff",
        });
    }
    if head.starts_with(JXL_SIGNATURE) || head.starts_with(JXL_CODESTREAM) {
        return Some("image/jxl");
    }
    if head.starts_with(RAF_SIGNATURE) {
        return Some("image/x-fuji-raf");
    }
    if head.get(4..8) != Some(b"ftyp") {
        return None;
    }
    match head.get(8..12)? {
        brand if brand == CR3_BRAND => Some("image/x-canon-cr3"),
        b"avif" | b"avis" => Some("image/avif"),
        b"heic" | b"heix" | b"heim" | b"heis" | b"hevc" | b"hevx" => Some("image/heic"),
        b"mif1" | b"msf1" => Some("image/heif"),
        _ => None,
    }
}
