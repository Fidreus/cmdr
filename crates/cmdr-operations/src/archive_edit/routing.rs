//! Shared detection and path primitives every archive-edit route builds on: the
//! archive-boundary inner-path helpers, the zip-only write guard (the single
//! write-side chokepoint that refuses tar/7z), the document-container test, and the duplicate-existence
//! oracle the create/rename pre-check consults. The per-flow routes (`copy_into`,
//! `move_out`, `driver`) layer their planning and drivers on top of these.

use cmdr_fs::app_path::{AppName, AppPath, AppPathBuf, PathArithmetic, RelativeAppPath, RelativeAppPathBuf};
use std::borrow::Cow;
use std::ffi::OsStr;
use std::sync::Arc;

use super::super::host::EngineHost;
use super::super::types::{CompressFormat, ReadOnlySide, WriteOperationError};
use cmdr_archive::{ArchiveFormat, ArchiveIndex, ArchiveVolume, LocalFileSource};
use cmdr_fs::archive_format::{NameVerdict, archive_name_verdict};
use cmdr_fs::volume::{LaneKey, RoutedKind, VolumeId};

/// The text a written entry takes for a native name: the name's own Unicode text, or
/// `None` for a name that has none (a Linux `caf\xE9.txt`, a Windows unpaired surrogate),
/// which the caller refuses typed: a counted skip for an item of a batch, an error for the
/// path an edit targets. ❌ Never a lossy look-alike: `caf\u{FFFD}.txt` can be a real entry.
///
/// Why such a name isn't written as its raw bytes instead (#1832): neither writer takes
/// them (`zip`'s `start_file` and `sevenz-rust2`'s entry name are `str`), and a zip name
/// without the UTF-8 flag doesn't read back as itself anyway: rc-zip decodes every such
/// name in one code page it guesses for the whole archive (CP437 or Shift_JIS), so
/// `caf\xE9.txt` lists as `cafΘ.txt`, extracts under that name, and can tip the guess for
/// the archive's other legacy names. An entry name in the index is text, and the read side
/// spells it through the archive's alphabet (`cmdr-archive` `volume_paths.rs`).
pub(crate) fn entry_name_text(name: &OsStr) -> Option<&str> {
    name.to_str()
}

/// [`entry_name_text`] for a name in app spelling (a listed row's, a selection's): its
/// escapes decoded, either alphabet, so a literal escape-range character goes in as itself;
/// `None` for one that spells no text. ❌ Never the app spelling itself (`wire()`), whose
/// escape code points would land in the archive as a different name.
pub(crate) fn app_entry_name_text(name: &AppName) -> Option<Cow<'_, str>> {
    name.native_text()
}

/// The archive `path` is inside (the path up to and including its first name carrying an
/// archive extension) and the names below it, by the app path's own split
/// (`archive_boundary_candidate_at`). `None` when no name carries one.
pub(crate) fn archive_and_inner(path: &AppPath) -> Option<(AppPathBuf, RelativeAppPathBuf)> {
    cmdr_fs::archive_format::archive_boundary_candidate_at(path)
}

/// Joins an archive-inner parent path and a new child name into a single
/// `/`-separated inner path (root-relative, no surrounding slashes). `None` for a parent
/// that isn't Unicode text: no entry of a zip is named that ([`entry_name_text`]).
pub(crate) fn join_inner_path(inner_parent: &RelativeAppPath, name: &str) -> Option<String> {
    let parent = normalize_inner_path(inner_parent)?;
    if parent.is_empty() {
        Some(name.to_string())
    } else {
        Some(format!("{parent}/{name}"))
    }
}

/// An archive-inner path (from [`archive_and_inner`]) in the `/`-separated,
/// surrounding-slash-free form the changeset uses, each name its own text
/// ([`app_entry_name_text`]), a `\\` read as a separator as zip writers on Windows spell one.
/// `None` for a name that isn't Unicode text: it names no entry ([`entry_name_text`]).
pub(crate) fn normalize_inner_path(inner: &RelativeAppPath) -> Option<String> {
    let mut names = Vec::new();
    for name in inner.names() {
        names.push(app_entry_name_text(AppName::from_app_spelling(name).ok()?)?.into_owned());
    }
    Some(names.join("/").replace('\\', "/").trim_matches('/').to_string())
}

/// The inner path of `path`, a file inside an archive, as a changeset names it. `None` for a path
/// that's inside none, and for a name no entry can have.
pub(crate) fn inner_path_of(path: &AppPath) -> Option<String> {
    normalize_inner_path(&archive_and_inner(path)?.1).filter(|inner| !inner.is_empty())
}

/// The lane every edit of the zip at `archive` takes, beside its drive's or alone: two rewrites of
/// one zip take turns, whoever asked for them. Two paths to one zip, through a link, are told apart
/// here and not in the edit itself (`zip_turns.rs`). ❗ By the path alone, since one zip can be reached
/// under two volume ids (the local disk's and its own drive's).
pub(crate) fn zip_lane(archive: &AppPath) -> LaneKey {
    LaneKey::new(format!("edited-zip:{}", archive.wire()))
}

/// The read-only refusal for a path that should have crossed an archive boundary
/// but didn't confirm (a mislabeled or vanished `.zip`).
///
/// `side` is the caller's to state: a move OUT of an archive is refused because
/// the SOURCE can't give up its files, while a copy in or a delete inside is the
/// DESTINATION refusing a write. Getting it wrong sends the user to fix the half
/// that was fine.
pub(super) fn read_only_error(path: &AppPath, side: ReadOnlySide) -> WriteOperationError {
    WriteOperationError::ReadOnlyDevice {
        path: crate::transfer::volume::failed_path_text(path),
        device_name: None,
        side,
    }
}

/// Refuses a mutation on a NON-ZIP archive. tar / 7z (and every other format) are
/// browse + extract only — only zip is writable, a document container that IS a
/// zip (`.docx`, `.epub`, `.jar`, …) included — so every archive-edit route
/// funnels through this guard before touching the (zip-only) mutator. A tar/7z
/// target returns the typed read-only refusal, leaving the archive untouched. The
/// routing predicates stay format-agnostic (they also gate reads and navigation);
/// this is the single write-side chokepoint.
///
/// The answer is the format the host REGISTERED the archive with
/// ([`registered_archive_format`]): for a built-in name its suffix's, and for a name
/// the person ADDED the one its bytes were confirmed as. With nothing routed there
/// (a host with no route for it), the built-in name answers by its suffix
/// ([`ensure_zip_writable`]), and an added name, which says no format, is refused.
/// `parent_volume_id` is the drive holding the archive, as the routing site resolved it.
pub(crate) async fn ensure_archive_writable(
    host: &EngineHost,
    parent_volume_id: &VolumeId,
    archive_path: &AppPath,
    side: ReadOnlySide,
) -> Result<(), WriteOperationError> {
    match registered_archive_format(host, parent_volume_id, archive_path).await {
        Some(ArchiveFormat::Zip | ArchiveFormat::Ooxml) => Ok(()),
        Some(_) => Err(read_only_error(archive_path, side)),
        None => ensure_zip_writable(archive_path, side),
    }
}

/// [`ensure_archive_writable`] by the NAME alone: writable for a built-in zip
/// suffix (`.zip`, `.cbz`) or document container (`.docx`, `.epub`, `.jar`, …:
/// `ArchiveFormat::Ooxml`, a zip too), refused for every other one. A name the
/// person added says no format, so it's refused here; ❌ never reach for this one
/// where such a name can arrive.
///
/// A document is writable because David decided so (#1736): Cmdr edits what it
/// can technically edit. What keeps one intact is the mutator's, not this guard's:
/// no `__MACOSX` sidecar goes in ([`is_document_container`]), and an EPUB's
/// `mimetype` stays first and stored. `crates/cmdr-archive/DETAILS.md` §
/// "Document containers are zips you can edit".
pub(crate) fn ensure_zip_writable(archive_path: &AppPath, side: ReadOnlySide) -> Result<(), WriteOperationError> {
    match verdict_of(archive_path) {
        Some(NameVerdict::Known(ArchiveFormat::Zip | ArchiveFormat::Ooxml)) => Ok(()),
        _ => Err(read_only_error(archive_path, side)),
    }
}

/// Whether the archive at `archive_path` is a document or app package
/// (`ArchiveFormat::Ooxml`: `.docx`, `.epub`, `.jar`, …, and a zip whose extension
/// the person added to the Docs & packs row), which an edit fills with nothing but
/// the person's own entries (`Changeset::document`). By the format the host
/// registered it with, the same answer [`ensure_archive_writable`] reads; with
/// nothing routed there, by the built-in name.
pub(crate) async fn is_document_container(
    host: &EngineHost,
    parent_volume_id: &VolumeId,
    archive_path: &AppPath,
) -> bool {
    match registered_archive_format(host, parent_volume_id, archive_path).await {
        Some(format) => format == ArchiveFormat::Ooxml,
        None => matches!(verdict_of(archive_path), Some(NameVerdict::Known(ArchiveFormat::Ooxml))),
    }
}

/// The format of the archive volume the host routes `archive_path` on
/// `parent_volume_id` to (the format it was registered with), or `None` when no
/// archive is routed there.
pub(crate) async fn registered_archive_format(
    host: &EngineHost,
    parent_volume_id: &VolumeId,
    archive_path: &AppPath,
) -> Option<ArchiveFormat> {
    let resolved = host.volumes().resolve(parent_volume_id, archive_path).await;
    if resolved.routed != Some(RoutedKind::Archive) {
        return None;
    }
    resolved
        .volume?
        .as_any()
        .downcast_ref::<ArchiveVolume>()
        .map(ArchiveVolume::format)
}

/// Which format a FRESH compress writes at `archive_path`, by its name suffix in
/// the BUILT-IN table, whatever the person edited in Settings: zip, or 7z (written
/// whole, never edited in place). Every other suffix gets the typed read-only
/// refusal before anything is registered or written, a document container
/// included: Compress makes archives, and a fresh `.docx` of the person's files
/// is no document any app opens. Editing an existing one is fine
/// ([`ensure_zip_writable`]).
pub(crate) fn creatable_format(archive_path: &AppPath) -> Result<CompressFormat, WriteOperationError> {
    let format = archive_path
        .file_name()
        .and_then(AppName::native_text)
        .and_then(|name| cmdr_fs::archive_format::builtin_format_for_name(&name));
    match format {
        Some(ArchiveFormat::Zip) => Ok(CompressFormat::Zip),
        Some(ArchiveFormat::SevenZ) => Ok(CompressFormat::SevenZ),
        _ => Err(read_only_error(archive_path, ReadOnlySide::Destination)),
    }
}

/// What `path`'s last name says about being an archive, read as its native text.
fn verdict_of(path: &AppPath) -> Option<NameVerdict> {
    archive_name_verdict(&path.file_name()?.native_text()?)
}

/// Whether `inner_path` already exists in the archive at `archive_path` (on its
/// parent drive `parent_volume_id`). The create/rename routing calls this to
/// reject a duplicate up front with the app's typed already-exists error, so the
/// mutator never builds a temp for an edit `zip` would only reject at write time
/// (`Duplicate filename`).
///
/// Dispatches on the parent like `run_managed_edit`: a LOCAL (or unregistered —
/// always a local edit) parent parses the central directory straight off the real
/// `.zip` file (zero network, no volume registration needed); a REMOTE (direct SMB
/// / MTP) parent has no local file to open, so it reads the central directory
/// through the parent volume (a ranged tail read via `resolve`, NOT a full pull).
///
/// An unresolvable or unreadable archive resolves to `false`: it isn't a known
/// duplicate, so routing proceeds and the managed op surfaces the real fault
/// through its normal error path rather than being masked here.
pub async fn archive_inner_exists(
    host: &EngineHost,
    parent_volume_id: &VolumeId,
    archive_path: &AppPath,
    inner_path: &str,
) -> bool {
    // Plain `get`: only whether the parent drive is remote; the inner read below resolves.
    let parent = host.volumes().get(parent_volume_id);
    let is_remote = parent.as_ref().is_some_and(|p| !p.supports_local_fs_access());

    if is_remote {
        // Joined the app path's way: on Windows `Path::join` put a `\` after the
        // remote archive (`/share/a.zip\dir/x.txt`), a name no route serves, so a
        // duplicate went unseen until the edit itself failed. An inner path no typed
        // join takes (a `..`) isn't a known duplicate.
        let archive = archive_path;
        // The index's normalization: a trailing `/`, a `//`, or a `.` name the same entry,
        // so the friendly "already exists" still answers for them.
        let inner: Vec<&str> = inner_path
            .split('/')
            .filter(|name| !name.is_empty() && *name != ".")
            .collect();
        let inner_path = inner.join("/");
        let full_path = if inner_path.is_empty() {
            archive.to_owned()
        } else {
            let Some(joined) = RelativeAppPath::new(&inner_path)
                .ok()
                .and_then(|inner| archive.join_relative(inner).ok())
            else {
                return false;
            };
            joined
        };
        let resolved = host.volumes().resolve(parent_volume_id, &full_path).await;
        return match resolved.volume {
            Some(volume) if resolved.routed == Some(RoutedKind::Archive) => volume.exists(&full_path).await,
            _ => false,
        };
    }

    // The local file as the OS spells it; one with no native spelling is no known duplicate.
    let Some(archive_path) = archive_path.native_if_any() else {
        return false;
    };
    let inner_path = inner_path.to_string();
    host.runtime()
        .spawn_blocking(move || {
            let Ok(source) = LocalFileSource::open(&archive_path) else {
                return false;
            };
            // Mutation is zip-only, so the oracle always parses as zip (no password:
            // a zip's central directory is plaintext even when its entries aren't).
            let Ok(index) = ArchiveIndex::parse(Arc::new(source), ArchiveFormat::Zip, None) else {
                return false;
            };
            index.exists(&inner_path)
        })
        .await
        .unwrap_or(false)
}
