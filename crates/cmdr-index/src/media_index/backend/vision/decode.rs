//! The in-memory decode every Vision and CLIP request starts from: the file's compressed bytes, through
//! ImageIO, to one downscaled `CGImage`.

use objc2::rc::autoreleasepool;
use objc2_core_foundation::{
    CFData, CFDictionary, CFNumber, CFNumberType, CFRetained, CFString, CFType, kCFBooleanFalse, kCFBooleanTrue,
    kCFTypeDictionaryKeyCallBacks, kCFTypeDictionaryValueCallBacks,
};
use objc2_core_graphics::CGImage;
use objc2_image_io::{
    CGImageSource, kCGImagePropertyPixelHeight, kCGImagePropertyPixelWidth,
    kCGImageSourceCreateThumbnailFromImageAlways, kCGImageSourceCreateThumbnailWithTransform,
    kCGImageSourceThumbnailMaxPixelSize, kCGImageSourceTypeIdentifierHint,
};

use super::raw_size_check::{PictureFrom, is_a_picture, needs_a_size_check, picture_from};
use crate::media_index::backend::VisionError;
use crate::media_index::backend::platform::local_read::{ImageFiles, read_local_image};
use crate::media_index::raw_types::type_hint_for;

/// The longest-edge pixel size the in-memory decode downscales to before OCR. Vision
/// text recognition gains little above a few thousand pixels while a full-resolution
/// decode of a 48-megapixel photo would spike ~190 MB of bitmap; capping the long
/// edge here bounds the decoded bitmap to ~36 MB and keeps small text legible
/// (media_index Decision 5 — feed a downscaled decode, never the original).
const MAX_OCR_DIMENSION: i64 = 3072;

/// Decode an image downscaled in-memory (no thumbnail files — media_index Decision 5),
/// returning the `CGImage` for the Vision requests. Fails closed to a typed
/// [`VisionError`] on any hostile input.
///
/// `prefetched` carries the compressed bytes when the enrich layer already read them
/// (the network case — read under a timeout OFF this thread); when `None`, the bytes
/// are read from `path` here (the local case). A network read is NEVER done here (it
/// would block this serialized thread on a hung mount).
pub(super) fn decode_thumbnail(path: &str, prefetched: Option<&[u8]>) -> Result<CFRetained<CGImage>, VisionError> {
    let owned;
    let bytes: &[u8] = match prefetched {
        Some(b) => b,
        None => {
            owned = read_local_image(&ImageFiles, path)?;
            &owned
        }
    };

    // SAFETY: `bytes.as_ptr()` is valid for `bytes.len()` initialized bytes for the
    // duration of the call; `CFDataCreate` copies them, so the buffer needn't outlive
    // it. A null allocator selects the default. Returns a +1 `CFRetained` (Create rule).
    let data = unsafe { CFData::new(None, bytes.as_ptr(), bytes.len() as isize) }
        .ok_or_else(|| VisionError::Decode(format!("CFData allocation failed for '{path}'")))?;

    // The name is only a hint: a file that isn't what its extension says (a JPEG named
    // `.pef`) decodes by its bytes, as it would with no hint at all.
    type_hint_for(path)
        .and_then(|hint| thumbnail_of(path, &data, Some(hint)))
        .or_else(|| thumbnail_of(path, &data, None))
        .ok_or_else(|| VisionError::Decode(format!("no decodable image in '{path}'")))
}

/// One ImageIO decode of `data`, the bytes of the file at `path`: downscaled, upright, from
/// the full image, or from the camera's own preview for a RAW too big to develop
/// (`raw_size_check.rs`). `type_hint` is the type identifier ImageIO is told to expect;
/// `None` lets it go by the bytes alone. Everything the attempt held is released on return, so
/// a second one doesn't add to it.
pub(super) fn thumbnail_of(path: &str, data: &CFData, type_hint: Option<&'static str>) -> Option<CFRetained<CGImage>> {
    autoreleasepool(|_| {
        let source_options = type_hint.map(source_options);
        // SAFETY: `data` is a valid `CFData`; the options are null or a valid CFDictionary
        // of the documented ImageIO key. Returns a +1 `CFRetained` (Create rule), or `None`
        // for undecodable data.
        let source = unsafe { CGImageSource::with_data(data, source_options.as_deref()) }?;
        let from = if needs_a_size_check(path) {
            // SAFETY: `source` is a valid `CGImageSource`; the getter returns its type as a
            // retained `CFString`, or `None`.
            let found = unsafe { source.r#type() }.map(|found| found.to_string());
            picture_from(path, found.as_deref().unwrap_or_default(), pixel_size(&source))
        } else {
            PictureFrom::Whole
        };
        if from == PictureFrom::Nothing {
            return None;
        }
        let options = thumbnail_options(from == PictureFrom::Whole);
        // SAFETY: `source` is a valid `CGImageSource`; index 0 is the primary image (a
        // decodable source has count >= 1, and an out-of-range index yields `None`, not
        // UB); `options` is a valid CFDictionary of the documented ImageIO keys. Returns a
        // +1 `CFRetained<CGImage>` (Create rule), or `None` if the image can't be decoded.
        unsafe { source.thumbnail_at_index(0, Some(&options)) }.filter(|image| {
            from == PictureFrom::Whole
                || is_a_picture(CGImage::width(Some(image)) as u64, CGImage::height(Some(image)) as u64)
        })
    })
}

/// The size of a source's first image, read from its header: no pixels are decoded.
fn pixel_size(source: &CGImageSource) -> Option<(u64, u64)> {
    // SAFETY: `source` is a valid `CGImageSource`; null options are allowed, and an index out of
    // range yields `None`. Returns a +1 `CFRetained` (Create rule).
    let properties = unsafe { source.properties_at_index(0, None) }?;
    let number = |key: &CFString| -> Option<u64> {
        // SAFETY: `properties` is a valid `CFDictionary` keyed by `CFString`s, and `key` is one.
        // The value is borrowed from it (Get rule) and read before it's released.
        let value = unsafe { properties.value((&raw const *key).cast()) };
        // SAFETY: a non-null value of a property list is a valid CF object, alive as long as
        // `properties` is; `downcast_ref` checks that it's a number.
        let value = unsafe { value.cast::<CFType>().as_ref() }?;
        u64::try_from(value.downcast_ref::<CFNumber>()?.as_i64()?).ok()
    };
    // SAFETY: reading an extern static is `unsafe`; both are immutable, non-null ImageIO
    // `CFString` constants, valid for the whole run.
    let (width, height) = unsafe { (kCGImagePropertyPixelWidth, kCGImagePropertyPixelHeight) };
    Some((number(width)?, number(height)?))
}

/// The source options that carry a type hint (`kCGImageSourceTypeIdentifierHint`).
fn source_options(type_hint: &'static str) -> CFRetained<CFDictionary> {
    let hint = CFString::from_static_str(type_hint);
    // SAFETY: reading an extern static is `unsafe`; this one is an immutable, non-null
    // ImageIO `CFString` constant, valid for the whole run.
    let mut key: *const core::ffi::c_void = unsafe { (kCGImageSourceTypeIdentifierHint as *const CFString).cast() };
    let mut value: *const core::ffi::c_void = (&raw const *hint).cast();
    // SAFETY: `key` and `value` each point at one CF object pointer, matching the count of
    // 1; the standard CF type callbacks retain both, so `hint` needn't outlive this call; a
    // null allocator selects the default. Returns a +1 `CFRetained` (Create rule).
    unsafe {
        CFDictionary::new(
            None,
            &raw mut key,
            &raw mut value,
            1,
            &raw const kCFTypeDictionaryKeyCallBacks,
            &raw const kCFTypeDictionaryValueCallBacks,
        )
    }
    .expect("CFDictionaryCreate never returns null for valid inputs")
}

/// Build the ImageIO thumbnail options: always synthesize from the full image, or take only
/// a picture the file stores (never decoding the image when it has none),
/// respect the EXIF orientation (so text is upright), and cap the long edge at
/// [`MAX_OCR_DIMENSION`].
fn thumbnail_options(from_full_image: bool) -> CFRetained<CFDictionary> {
    let max_dim = MAX_OCR_DIMENSION;
    // SAFETY: a valid pointer to `max_dim` (lives for this call); the type tag matches
    // the `i64` payload. Returns a +1 `CFRetained` (Create rule).
    let max_number = unsafe {
        CFNumber::new(
            None,
            CFNumberType::SInt64Type,
            (&raw const max_dim).cast::<core::ffi::c_void>(),
        )
    }
    .expect("CFNumberCreate never returns null for a valid SInt64");

    // Keys are the ImageIO CFString constants; values are the CFNumber and the CF
    // boolean true. The arrays hold `*const c_void` element pointers into objects that
    // outlive the `CFDictionaryCreate` call (which retains them via the CF callbacks).
    // SAFETY: `kCFBooleanTrue`, `kCFBooleanFalse`, and the three `kCGImageSource*` keys are non-null
    // CoreFoundation/ImageIO constant statics on macOS; reading an extern static is
    // `unsafe`, and these are immutable framework constants valid for the whole run.
    let (mut keys, mut values): ([*const core::ffi::c_void; 3], [*const core::ffi::c_void; 3]) = unsafe {
        let true_value: *const core::ffi::c_void =
            (kCFBooleanTrue.expect("kCFBooleanTrue is a CF constant") as *const CFBooleanRef).cast();
        let keys = [
            (kCGImageSourceThumbnailMaxPixelSize as *const CFString).cast(),
            (kCGImageSourceCreateThumbnailFromImageAlways as *const CFString).cast(),
            (kCGImageSourceCreateThumbnailWithTransform as *const CFString).cast(),
        ];
        let false_value: *const core::ffi::c_void =
            (kCFBooleanFalse.expect("kCFBooleanFalse is a CF constant") as *const CFBooleanRef).cast();
        let always = if from_full_image { true_value } else { false_value };
        let values = [(&*max_number as *const CFNumber).cast(), always, true_value];
        (keys, values)
    };

    // SAFETY: `keys`/`values` are valid, equal-length (3) arrays of CF object
    // pointers; the standard CF type key/value callbacks retain+release them (so they
    // needn't outlive this dictionary); a null allocator selects the default. Returns a
    // +1 `CFRetained` (Create rule).
    unsafe {
        CFDictionary::new(
            None,
            keys.as_mut_ptr(),
            values.as_mut_ptr(),
            3,
            &raw const kCFTypeDictionaryKeyCallBacks,
            &raw const kCFTypeDictionaryValueCallBacks,
        )
    }
    .expect("CFDictionaryCreate never returns null for valid inputs")
}

/// The concrete `CFBoolean` type behind `kCFBooleanTrue`. `objc2-core-foundation`
/// types it as `CFBoolean`; aliased locally only to keep the pointer casts above
/// readable.
type CFBooleanRef = objc2_core_foundation::CFBoolean;
