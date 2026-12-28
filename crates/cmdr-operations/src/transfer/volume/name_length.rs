//! How long a path's last name is where it's stored, for telling a name refused for its length.

use cmdr_fs::app_path::AppPath;

/// `app`'s last name as the native bytes it spells, split by the app path: a POSIX
/// volume's `a\b.txt` is one name on every host, where Windows' `Path` measured `b.txt`
/// and missed a name the share refused for its length. Byte for byte `Path`'s name on
/// macOS and Linux, a name that isn't UTF-8 included.
fn leaf_of(app: &AppPath) -> Option<Vec<u8>> {
    let name = cmdr_fs::app_path::PathArithmetic::file_name(app)?;
    // An escape that isn't bytes (a Windows unpaired surrogate) counts as its app text.
    Some(name.native_bytes().into_owned())
}

/// The byte length of `path`'s last name as the native bytes it spells.
pub(super) fn leaf_bytes(path: &AppPath) -> usize {
    leaf_of(path).map_or(0, |name| name.len())
}

/// Whether `path`'s last component is longer than any filesystem Cmdr writes
/// to can store (`cmdr_fs::validation::over_every_name_limit`). `path` is the failure's
/// context text, a path the walk built, read as a listed row reads
/// (`AppPath::from_listed_row`): for canonical text the `std::path` value byte for byte, so
/// the name measured is the one the volume refused; a climbing text has no name to measure.
pub(super) fn over_every_name_limit(path: &str) -> bool {
    AppPath::from_listed_row(path)
        .ok()
        .and_then(|app| leaf_of(&app))
        .is_some_and(|name| cmdr_fs::validation::over_every_name_limit(&String::from_utf8_lossy(&name)))
}
