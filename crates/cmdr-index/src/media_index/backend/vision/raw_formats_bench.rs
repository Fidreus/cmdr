//! What ImageIO makes of each camera RAW, with and without its type hint: the measurement
//! behind `indexed` in `crates/cmdr-image-formats` (its `DETAILS.md` § What the index decodes).
//! Ignored: it needs a folder of real samples, which never go into the repo.
//!
//! ```sh
//! CMDR_RAW_DIR=/path/to/samples cargo nextest run -p cmdr-index --run-ignored only raw_formats_bench --no-capture
//! ```
//!
//! The last column is what the index's own decode makes of the file. For its peak memory, set
//! `CMDR_RAW_MODE=index`, which leaves the other two out, keep one sample in the folder, and run the
//! test binary under `/usr/bin/time -l`: "peak memory footprint" is the number, ❌ never the
//! resident size, which misses most of what a big RAW takes. `=bytes` and `=hint` run one of the two.

use objc2::rc::autoreleasepool;
use objc2_core_foundation::CFData;
use objc2_core_graphics::CGImage;

use super::decode::{decode_thumbnail, thumbnail_of};
use crate::media_index::backend::platform::local_read::{ImageFiles, read_local_image};

/// Every RAW in `cmdr_image_formats`' table with the type it could be named as, the ones the
/// index doesn't hint included. macOS has no type for the last three, so they try the nearest.
const CANDIDATE_TYPES: &[(&str, &str)] = &[
    ("dng", "com.adobe.raw-image"),
    ("cr2", "com.canon.cr2-raw-image"),
    ("cr3", "com.canon.cr3-raw-image"),
    ("nef", "com.nikon.raw-image"),
    ("arw", "com.sony.arw-raw-image"),
    ("raf", "com.fuji.raw-image"),
    ("orf", "com.olympus.raw-image"),
    ("rw2", "com.panasonic.rw2-raw-image"),
    ("srw", "com.samsung.raw-image"),
    ("pef", "com.pentax.raw-image"),
    ("nrw", "com.nikon.nrw-raw-image"),
    ("sr2", "com.sony.sr2-raw-image"),
    ("srf", "com.sony.raw-image"),
    ("rwl", "com.leica.rwl-raw-image"),
    ("3fr", "com.hasselblad.3fr-raw-image"),
    ("fff", "com.hasselblad.fff-raw-image"),
    ("erf", "com.epson.raw-image"),
    ("dcr", "com.kodak.raw-image"),
    ("kdc", "com.kodak.raw-image"),
    ("mef", "com.adobe.raw-image"),
    ("gpr", "com.adobe.raw-image"),
];

fn candidate_type(path: &str) -> Option<&'static str> {
    let extension = cmdr_fs::file_extension::os_extension(path)?;
    CANDIDATE_TYPES
        .iter()
        .find(|(raw, _)| raw.eq_ignore_ascii_case(extension))
        .map(|(_, type_identifier)| *type_identifier)
}

#[test]
#[ignore = "a measurement over real RAW samples; run it by name with CMDR_RAW_DIR"]
#[allow(
    clippy::print_stdout,
    reason = "an ignored measurement prints its table for `--no-capture`; it never runs in the app or CI"
)]
fn raw_formats_with_and_without_a_type_hint() {
    let dir = std::env::var("CMDR_RAW_DIR").expect("CMDR_RAW_DIR names the folder of samples");
    let mode = std::env::var("CMDR_RAW_MODE").unwrap_or_default();
    let mut paths: Vec<String> = cmdr_fs::dir_read::read_dir(cmdr_fs::native_text::os_path_buf(&dir))
        .expect("the samples folder lists")
        .flatten()
        .map(|entry| entry.path().to_string_lossy().into_owned())
        .collect();
    paths.sort();
    for path in paths {
        let bytes = read_local_image(&ImageFiles, &path).expect("a sample reads");
        let size = |hint: Option<&'static str>| {
            autoreleasepool(|_| {
                let data = CFData::from_bytes(&bytes);
                thumbnail_of("", &data, hint).map_or("fails".to_string(), |image| {
                    format!("{}x{}", CGImage::width(Some(&image)), CGImage::height(Some(&image)))
                })
            })
        };
        let by_bytes = if matches!(mode.as_str(), "hint" | "index") {
            "-".to_string()
        } else {
            size(None)
        };
        let by_hint = match candidate_type(&path) {
            Some(hint) if !matches!(mode.as_str(), "bytes" | "index") => size(Some(hint)),
            _ => "-".to_string(),
        };
        let indexed = autoreleasepool(|_| match decode_thumbnail(&path, Some(&bytes)) {
            Ok(image) => format!("{}x{}", CGImage::width(Some(&image)), CGImage::height(Some(&image))),
            Err(_) => "fails".to_string(),
        });
        let name = path.rsplit('/').next().unwrap_or(&path);
        println!("{name}\tno hint: {by_bytes}\thint: {by_hint}\tthe index: {indexed}");
    }
}
