//! What the index takes from a camera RAW, by its size: the whole picture, or the preview the camera
//! stored where developing the picture would take too much memory. The measurements behind it:
//! `crates/cmdr-image-formats/DETAILS.md` § What the index decodes.

/// RAWs that ImageIO develops from the sensor's data, which takes 90 to 140 MB per megapixel:
/// 2.5 GB for a 24-megapixel ARW. The other RAWs mostly answer with a big picture the camera
/// stored, in a few hundred MB at any size.
const DEVELOPED_RAWS: &[&str] = &["arw", "rwl"];

/// The most pixels a [`DEVELOPED_RAWS`] file may have to be developed: about 2 GB of memory.
const MAX_DEVELOPED_PIXELS: u64 = 14_000_000;

/// The shortest long edge that counts as the photo. Below it is a postage stamp, whose text and
/// labels would be stored as the photo's.
const MIN_PICTURE_EDGE: u64 = 1_000;

/// What the index takes from a source ImageIO opened.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum PictureFrom {
    /// The image itself.
    Whole,
    /// The preview the camera stored: developing the image would take too much memory.
    Preview,
    /// Nothing: all there is is a postage stamp.
    Nothing,
}

/// Whether what the index takes from the file at `path` depends on its size, so
/// [`picture_from`] has to be asked.
pub(super) fn needs_a_size_check(path: &str) -> bool {
    cmdr_fs::file_extension::os_extension(path)
        .is_some_and(|extension| is_developed(extension) || extension.eq_ignore_ascii_case("3fr"))
}

/// What to take from a source of `type_identifier` (what ImageIO found the bytes to be) and
/// `size` pixels, for the file at `path`. A name can be wrong, so a JPEG called `.arw` is still
/// read whole. A RAW that doesn't say its size is taken for a big one.
pub(super) fn picture_from(path: &str, type_identifier: &str, size: Option<(u64, u64)>) -> PictureFrom {
    let Some(extension) = cmdr_fs::file_extension::os_extension(path) else {
        return PictureFrom::Whole;
    };
    if is_developed(extension) {
        let small = size.is_some_and(|(width, height)| width.saturating_mul(height) <= MAX_DEVELOPED_PIXELS);
        return if small || !type_identifier.ends_with("raw-image") {
            PictureFrom::Whole
        } else {
            PictureFrom::Preview
        };
    }
    // Older Hasselblads keep a 320 px picture where newer ones keep a big one.
    if extension.eq_ignore_ascii_case("3fr")
        && type_identifier == "public.tiff"
        && size.is_some_and(|(width, height)| !is_a_picture(width, height))
    {
        return PictureFrom::Nothing;
    }
    PictureFrom::Whole
}

/// Whether a stored picture of this size is big enough to stand for the photo.
pub(super) fn is_a_picture(width: u64, height: u64) -> bool {
    width.max(height) >= MIN_PICTURE_EDGE
}

fn is_developed(extension: &str) -> bool {
    DEVELOPED_RAWS.iter().any(|raw| raw.eq_ignore_ascii_case(extension))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A 24-megapixel Sony took 2.5 GB to develop, so a big one is read from its preview.
    #[test]
    fn a_big_sensor_read_is_answered_by_the_cameras_preview() {
        const ARW: &str = "com.sony.arw-raw-image";
        let whole = [
            ("/p/fx3.arw", ARW, Some((4_240, 2_832))),
            // A JPEG and a TIFF by another name, and a RAW that answers with a stored picture.
            ("/p/a.arw", "public.jpeg", Some((6_000, 4_000))),
            ("/p/a.rwl", "public.tiff", None),
            ("/p/d850.nef", "com.nikon.raw-image", Some((8_256, 5_504))),
            ("/p/x2d.3fr", "public.tiff", Some((3_888, 2_918))),
        ];
        for (path, found, size) in whole {
            assert_eq!(picture_from(path, found, size), PictureFrom::Whole, "{path}");
        }
        let preview = [
            ("/p/a7.ARW", ARW, Some((6_000, 4_000))),
            ("/p/unsized.arw", ARW, None),
            ("/p/dlux7.rwl", "com.panasonic.raw-image", Some((4_736, 3_552))),
            ("/p/hostile.arw", ARW, Some((u64::MAX, u64::MAX))),
        ];
        for (path, found, size) in preview {
            assert_eq!(picture_from(path, found, size), PictureFrom::Preview, "{path}");
        }
        assert_eq!(
            picture_from("/p/h4d.3fr", "public.tiff", Some((320, 240))),
            PictureFrom::Nothing
        );
    }

    /// The caller asks for a size only when this says so, so it has to cover every answer above.
    #[test]
    fn only_the_formats_whose_size_matters_are_measured() {
        for path in ["/p/a.arw", "/p/a.RWL", "/p/a.3fr"] {
            assert!(needs_a_size_check(path), "{path}");
        }
        for path in ["/p/a.nef", "/p/a.jpg", "/p/a.cr3", "/p/arw"] {
            assert!(!needs_a_size_check(path), "{path}");
        }
    }
}
