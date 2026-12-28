// The lint set this crate is held to lives in the workspace root's
// `[workspace.lints]`, opted into by `Cargo.toml`'s `lints.workspace = true`.
// `unused_crate_dependencies` can't go with them: it's judged per compilation
// unit, so it belongs on the lib alone. `missing_docs` and `unreachable_pub` are
// this crate's own contract, as in every crate whose surface is capped.
#![warn(unused_crate_dependencies)]
#![warn(unreachable_pub)]
#![deny(missing_docs)]

//! Every still-image format Cmdr names by extension, and what each part of Cmdr
//! does with it: THE one table. `cmdr-media-meta` (Multi-Rename's photo fields,
//! `inspect_file`'s EXIF) reads the formats marked [`ImageFormat::exif`], the
//! image index (`cmdr-index`) enriches the ones marked [`ImageFormat::indexed`],
//! and "Tell me about this" (`cmdr-about`) claims every one as a picture.
//!
//! A consumer whose reach differs says so through a capability here, never a
//! list of its own. Why a crate of its own, and how each capability was
//! decided: `DETAILS.md`.

/// What a format holds.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ImageFamily {
    /// A finished picture: JPEG, PNG, HEIC, and the like.
    Picture,
    /// A camera's sensor data (RAW). The image index pairs it with a same-stem
    /// JPEG and enriches the JPEG instead.
    CameraRaw,
}

/// One format: its extension and what Cmdr does with it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ImageFormat {
    /// The extension, lowercase, without the dot.
    pub extension: &'static str,
    /// Picture or camera RAW.
    pub family: ImageFamily,
    /// `cmdr-media-meta` reads its EXIF: a reader finds the block by content
    /// (`read_photo`), and a test there holds every such format to one.
    pub exif: bool,
    /// The image index decodes it through macOS ImageIO for text and labels.
    /// Narrower than [`exif`](Self::exif): a picture format has to decode on every
    /// macOS Cmdr supports, a RAW at full size on the one it was measured on
    /// (`DETAILS.md` § What the index decodes).
    pub indexed: bool,
    /// The size the file states (its frame, or its EXIF) is the photo's. False for
    /// a RAW that states only a thumbnail's, whose size `cmdr-media-meta` and
    /// `inspect_file` then leave out: a wrong size in a filename is worse than none.
    pub states_size: bool,
}

impl ImageFormat {
    const fn new(extension: &'static str, family: ImageFamily) -> Self {
        Self {
            extension,
            family,
            exif: false,
            indexed: false,
            states_size: true,
        }
    }

    const fn picture(extension: &'static str) -> Self {
        Self::new(extension, ImageFamily::Picture)
    }

    const fn raw(extension: &'static str) -> Self {
        Self::new(extension, ImageFamily::CameraRaw)
    }

    const fn exif(self) -> Self {
        Self { exif: true, ..self }
    }

    const fn indexed(self) -> Self {
        Self { indexed: true, ..self }
    }

    const fn thumbnail_sized(self) -> Self {
        Self {
            states_size: false,
            ..self
        }
    }
}

/// Every format, one row each. ❗ Adding a row makes the name a picture
/// everywhere at once; a capability is only set once its consumer is proven to
/// handle the format.
pub const IMAGE_FORMATS: &[ImageFormat] = &[
    // Pictures.
    ImageFormat::picture("jpg").exif().indexed(),
    ImageFormat::picture("jpeg").exif().indexed(),
    ImageFormat::picture("png").exif().indexed(),
    ImageFormat::picture("heic").exif().indexed(),
    ImageFormat::picture("heif").exif().indexed(),
    ImageFormat::picture("webp").exif().indexed(),
    ImageFormat::picture("tif").exif().indexed(),
    ImageFormat::picture("tiff").exif().indexed(),
    ImageFormat::picture("gif").indexed(),
    ImageFormat::picture("bmp").indexed(),
    // ImageIO decodes these from macOS 13 (AVIF) and 14 (JPEG XL), and Cmdr
    // runs from 10.15, so the index leaves them out.
    ImageFormat::picture("avif").exif(),
    ImageFormat::picture("jxl").exif(),
    ImageFormat::picture("ico"),
    ImageFormat::picture("psd"),
    // Camera RAW the index reads at full size (measured: `DETAILS.md` § What the index
    // decodes).
    ImageFormat::raw("dng").exif().indexed(),
    ImageFormat::raw("cr2").exif().indexed(),
    ImageFormat::raw("cr3").exif().indexed(),
    ImageFormat::raw("nef").exif().indexed(),
    ImageFormat::raw("arw").exif().indexed(),
    ImageFormat::raw("raf").exif().indexed(),
    ImageFormat::raw("orf").exif().indexed(),
    ImageFormat::raw("rw2").exif().indexed(),
    ImageFormat::raw("srw").exif().indexed(),
    ImageFormat::raw("pef").exif().indexed(),
    ImageFormat::raw("nrw").exif().indexed(),
    // SR2 (DSC-R1) and MEF (Mamiya ZD) state only a thumbnail's size
    // (`crates/cmdr-media-meta/DETAILS.md` § The readers).
    ImageFormat::raw("sr2").exif().indexed().thumbnail_sized(),
    ImageFormat::raw("srf").exif().indexed(),
    ImageFormat::raw("rwl").exif().indexed(),
    ImageFormat::raw("3fr").exif().indexed(),
    ImageFormat::raw("erf").exif().indexed(),
    // Camera RAW whose EXIF we read but whose full picture the index doesn't reach, or not
    // within its memory (`DETAILS.md`).
    ImageFormat::raw("fff").exif(),
    ImageFormat::raw("dcr").exif(),
    ImageFormat::raw("kdc").exif(),
    ImageFormat::raw("mef").exif().thumbnail_sized(),
    ImageFormat::raw("gpr").exif(),
];

/// The format an extension names (without the dot, any case), or `None` when
/// it names no picture Cmdr knows.
pub fn image_format(extension: &str) -> Option<ImageFormat> {
    IMAGE_FORMATS
        .iter()
        .find(|format| format.extension.eq_ignore_ascii_case(extension))
        .copied()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_extension_is_lowercase_dotless_and_listed_once() {
        for (i, format) in IMAGE_FORMATS.iter().enumerate() {
            let ext = format.extension;
            assert!(!ext.is_empty() && !ext.contains('.'), "{ext}");
            assert_eq!(ext, ext.to_ascii_lowercase(), "{ext}");
            assert!(
                IMAGE_FORMATS[..i].iter().all(|earlier| earlier.extension != ext),
                "{ext} is listed twice"
            );
        }
    }

    #[test]
    fn a_lookup_ignores_case_and_knows_no_stranger() {
        assert_eq!(image_format("CR3").map(|f| f.family), Some(ImageFamily::CameraRaw));
        assert_eq!(image_format("Jpg").map(|f| f.indexed), Some(true));
        assert_eq!(image_format("avif").map(|f| (f.exif, f.indexed)), Some((true, false)));
        assert_eq!(image_format("txt"), None);
        assert_eq!(image_format(".jpg"), None);
        assert_eq!(image_format(""), None);
    }
}
