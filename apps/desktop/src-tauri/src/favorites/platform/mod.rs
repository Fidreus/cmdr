//! Which favorites a first launch seeds, and which letters the location picker ships with, per OS.
//! A platform seam (`docs/guides/platform-seams.md`): one arm per OS, picked below.

use cmdr_fs::volume::VolumeId;
use std::path::{Path, PathBuf};

#[cfg_attr(target_os = "macos", path = "macos.rs")]
#[cfg_attr(target_os = "linux", path = "linux.rs")]
#[cfg_attr(target_os = "windows", path = "windows.rs")]
mod imp;

/// Every arm answers with these signatures (`docs/guides/platform-seams.md` § The shape).
fn _signatures() {
    let _: fn(&Path) -> Vec<(PathBuf, &'static str, char)> = default_seed;
}

/// The folders a first launch seeds as favorites, in menu order, each with the name its row
/// shows and its default picker letter (`../letters.rs`).
///
/// The names are this OS's own words for the places (`docs/style-guide.md` § "Platform
/// vocabulary"), in English: a seeded name is written to `favorites.json` once and is the
/// user's to rename from then on, so it never follows the UI language. The letters are the
/// name's most telling free letter, clear of `C`, `I`, and `S`, which [`default_volume_letters`] takes.
pub(super) use imp::default_seed;

/// The default letters of the picker's non-favorite rows, by volume id: `C` for the boot disk (the
/// drive letter people coming from Total Commander expect), `S` for Servers, and on macOS `I`
/// for iCloud Drive.
pub(super) fn default_volume_letters() -> Vec<(VolumeId, char)> {
    [
        (cmdr_fs::volume::root_volume_id(), 'C'),
        (cmdr_fs::volume::network_volume_id(), 'S'),
    ]
    .into_iter()
    .chain(imp::cloud_letter())
    .collect()
}
