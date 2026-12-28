//! The camera RAW types whose pixels ImageIO only reaches when told the type up front, and
//! the marker on their rows that has them read once more.
//!
//! ImageIO picks its decoder from the bytes, and a TIFF-shaped RAW then reads as a plain TIFF:
//! its tiny embedded picture, or nothing. Naming the type (`kCGImageSourceTypeIdentifierHint`)
//! brings the full picture. Which formats need that is measured:
//! `crates/cmdr-image-formats/DETAILS.md` § What the index decodes. A RAW that decodes without
//! a hint stays off this list, so a hint never changes what already works.

use std::borrow::Cow;

/// Extension (lowercase) and the type identifier macOS knows it by. Fixed text, because
/// `UTType` needs macOS 11 and Cmdr runs from 10.15.
const HINTED_RAW_TYPES: &[(&str, &str)] = &[
    ("nef", "com.nikon.raw-image"),
    ("arw", "com.sony.arw-raw-image"),
    ("srw", "com.samsung.raw-image"),
    ("pef", "com.pentax.raw-image"),
    ("nrw", "com.nikon.nrw-raw-image"),
    ("sr2", "com.sony.sr2-raw-image"),
    ("srf", "com.sony.raw-image"),
    ("erf", "com.epson.raw-image"),
];

/// Ends the stored stamps of a hinted format. ❗ Changing it re-reads every such photo.
const HINTED_MARKER: &str = ";raw=hint1";

/// The type identifier to name to ImageIO for the file at `path`, or `None` to let it go by
/// the bytes alone.
pub(crate) fn type_hint_for(path: &str) -> Option<&'static str> {
    let extension = cmdr_fs::file_extension::os_extension(path)?;
    HINTED_RAW_TYPES
        .iter()
        .find(|(raw, _)| raw.eq_ignore_ascii_case(extension))
        .map(|(_, type_identifier)| *type_identifier)
}

/// The provenance stamp a row for `path` carries when `stamp` is the engine's (or the CLIP
/// model's) current one. A hinted format's says it was read with the hint, so a row from
/// before the hint is out of date and that photo is read once more, while every other
/// photo's stamp, and so its entry, stays as it is. An empty stamp ("never embedded") and
/// one that already carries the marker come back unchanged.
pub(crate) fn row_stamp<'a>(path: &str, stamp: &'a str) -> Cow<'a, str> {
    if stamp.is_empty() || stamp.ends_with(HINTED_MARKER) || type_hint_for(path).is_none() {
        Cow::Borrowed(stamp)
    } else {
        Cow::Owned(format!("{stamp}{HINTED_MARKER}"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_hint_follows_the_extension_in_any_case() {
        assert_eq!(type_hint_for("/p/a.pef"), Some("com.pentax.raw-image"));
        assert_eq!(type_hint_for("/p/A.PEF"), Some("com.pentax.raw-image"));
        for path in ["/p/a.jpg", "/p/a.cr3", "/p/pef", "/a.pef/b", ""] {
            assert_eq!(type_hint_for(path), None, "{path}");
        }
    }

    /// A hint for a format the index never reads would be dead weight.
    #[test]
    fn every_hinted_format_is_a_raw_the_index_reads() {
        for (extension, _) in HINTED_RAW_TYPES {
            let format = cmdr_image_formats::image_format(extension).expect("a known format");
            assert!(format.indexed, "{extension}");
            assert_eq!(format.family, cmdr_image_formats::ImageFamily::CameraRaw, "{extension}");
        }
    }

    #[test]
    fn only_a_hinted_formats_stamp_is_marked_and_only_once() {
        assert_eq!(row_stamp("/a.jpg", "e1"), "e1");
        assert_eq!(row_stamp("/a.cr3", "e1"), "e1");
        assert_eq!(row_stamp("/a.nef", ""), "");
        let marked = row_stamp("/a.nef", "e1").into_owned();
        assert_ne!(marked, "e1");
        assert_eq!(row_stamp("/a.nef", &marked), marked);
    }
}
