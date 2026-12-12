//! How [`ArchiveVolume`](super::ArchiveVolume) names things: the inner path a
//! volume path asks the index for, and the path an entry gets under the archive.
//!
//! Both are app-path arithmetic over the archive's own path (`strip_prefix`,
//! `join`), so a remote archive's `sftp://…/a.zip` keeps its `//` and a Windows
//! `C:/x/a.zip` never gains a `\`.
//!
//! ❗ **The archive's own alphabet, both ways** (#1310, `crates/cmdr-fs/DETAILS.md` §
//! "App paths"): an index name is the text the reading core decoded, and it enters an app
//! path through the format's namer (`ArchiveFormat::namer`: bytes for zip, tar, LZH, and cab,
//! UTF-16 units for 7z and RAR) with [`AppNameBuf::from_native_text`], so a literal
//! escape-range code point in an entry name stays literal. The way back is the exact inverse,
//! [`AppName::native_text_in`]; a name with no text in that alphabet (a raw byte, an unpaired
//! surrogate) names no entry, ❌ never a lossy look-alike that could name another one.
//!
//! A non-canonical path (a row door's spelling: a trailing `/`, a `/./`) reads at its
//! canonical twin; one with none (relative text, the root as `""`) names no entry.

use cmdr_fs::app_path::{AppName, AppNameBuf, AppPath, AppPathBuf, Namer, PathArithmetic, is_escape};
use cmdr_fs::volume::VolumeError;

/// The archive-inner path the index keys on for `path` (`/`-separated, no
/// surrounding slashes, root is `""`): `path` below `archive`, or `path`'s own
/// names when it isn't under it, each name decoded through `namer`. `None` for a path
/// holding a name with no text in that alphabet, or with no canonical twin (relative
/// text): it names no entry.
pub(super) fn inner_path(archive: &AppPath, path: &AppPath, namer: Namer) -> Option<String> {
    let archive = archive.to_canonical().ok()?;
    let path = path.to_canonical().ok()?;
    let relative = path.strip_prefix(&archive);
    let names: Vec<&str> = match relative.as_deref() {
        Some(relative) => relative.names().collect(),
        None => path.names().collect(),
    };
    let mut inner = Vec::with_capacity(names.len());
    for name in names {
        inner.push(AppName::from_app_spelling(name).ok()?.native_text_in(namer)?);
    }
    Some(inner.join("/"))
}

/// The path of the entry at the inner path `inner` (as the index spells it)
/// under `archive`, each name spelled through `namer`.
pub(super) fn entry_path(archive: &AppPath, inner: &str, namer: Namer) -> EntryPath {
    if !inner.is_empty()
        && let Ok(canonical) = archive.to_canonical()
        && let Some(joined) = joined_native(&canonical, inner, namer)
    {
        return EntryPath::Typed(joined);
    }
    EntryPath::Text(format!("{}/{inner}", archive.wire().trim_end_matches('/')))
}

/// `inner`'s names joined under `archive`, each through `namer`'s door, or `None` for a name
/// that is no name.
fn joined_native(archive: &AppPath, inner: &str, namer: Namer) -> Option<AppPathBuf> {
    let mut at = archive.to_owned();
    for name in inner.split('/') {
        at = at.join(&AppNameBuf::from_native_text(name, namer).ok()?).ok()?;
    }
    Some(at)
}

/// The text a row carries for the archive itself (`root()`'s, as a row).
pub(super) fn root_row_text(archive: &AppPath) -> String {
    archive.wire().into_owned()
}

/// An entry's path, typed, or as text joined by `/` for a shape the typed join
/// doesn't take (the archive's own entry, `inner` empty; a name that is no name).
pub(super) enum EntryPath {
    Typed(AppPathBuf),
    Text(String),
}

impl EntryPath {
    /// The row's `FileEntry.path` text, and the path a `NotFound` names.
    pub(super) fn row_text(self) -> String {
        match self {
            Self::Typed(path) => path.wire().into_owned(),
            Self::Text(text) => text,
        }
    }

    /// The typed path, for what a transfer keys on (a sequential extract's
    /// `source_path`), matching what the listing reports. A text entry reads at
    /// the row door, which keeps its spelling.
    ///
    /// # Errors
    ///
    /// `NotFound` for text the row door refuses (a `..`), which the reading core's
    /// name sanitizing never lets through.
    pub(super) fn into_app(self) -> Result<AppPathBuf, VolumeError> {
        match self {
            Self::Typed(path) => Ok(path),
            Self::Text(text) => match AppPath::from_listed_row(&text) {
                Ok(path) => Ok(path.into_owned()),
                Err(_) => Err(VolumeError::NotFound(text)),
            },
        }
    }
}

/// `name`'s path beside the archive at `path`, by app-path arithmetic. `name` is
/// native text, generated from the archive's own native name: text with no
/// escape-range character spells itself in the app, and one with such a
/// character is refused (`InvalidInput`), ❌ never read as an escape.
pub(super) fn sibling_path(path: &AppPath, name: &str) -> std::io::Result<AppPathBuf> {
    let refused = || std::io::Error::from(std::io::ErrorKind::InvalidInput);
    if name.chars().any(is_escape) {
        return Err(refused());
    }
    let name = AppName::from_app_spelling(name).map_err(|_| refused())?;
    path.with_file_name(name).map_err(std::io::Error::other)
}
