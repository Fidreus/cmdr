//! A downloaded archive's mark on everything an operation creates out of it: Gatekeeper's
//! quarantine on macOS, the Mark of the Web on Windows ([`DownloadMark`], which says why).
//! "Quarantine" below names either.
//!
//! **What travels.** The archive file's own value, byte for byte, onto each item
//! the operation CREATED: every file it writes (an Overwrite replaces the file, so
//! the new one wears it too), every folder its walk made, ❌ never a folder it
//! merged into, and an archive Compress makes of what's inside. Only onto a
//! destination that stores xattrs. Windows marks files only, as Explorer's
//! "Extract all" does, and the local disk keeps that one xattr as the file's
//! `Zone.Identifier` stream. Linux has no mark.
//!
//! **Where it happens.** A file's goes in with the rest of what its source
//! carries: [`quarantine_stream`] adds it to the stream's xattrs, and the
//! destination puts it on the staged temp with the others, before the mode and
//! the landing rename (`cmdr_fs::metadata::apply_staged` owns that order). A
//! folder gets it through `Volume::apply_metadata` the moment the walk creates
//! it, ❌ never in `folder_metadata.rs`'s pass, which skips a folder with no
//! source date (a zip's implicit folders) and every folder of a cancelled or
//! failed subtree: exactly the shape that leaves an extracted `.app` bundle
//! unquarantined around quarantined files. An xattr on a fresh, empty folder
//! blocks nothing and bumps no date.
//!
//! **Cost.** One `getxattr` on the archive per operation (cached on
//! `WriteOperationState`), then nothing per file beyond the xattr write the
//! destination already makes, and one `apply_metadata` per created folder, only
//! when the archive had a quarantine. Every non-archive source answers `None`
//! from `Volume::local_backing_file` with no syscall.

use std::sync::Arc;

use cmdr_fs::app_path::AppPath;
use cmdr_fs::metadata::Xattr;
use cmdr_fs::volume::{DownloadMark, Volume, VolumeReadStream};

use super::super::super::state::WriteOperationState;

/// Wraps `stream` so its xattrs carry the archive's quarantine, when
/// `source_volume` is a quarantined archive. Any other source gets its stream back
/// untouched.
pub(super) fn quarantine_stream(
    state: &WriteOperationState,
    source_volume: &Arc<dyn Volume>,
    stream: Box<dyn VolumeReadStream>,
) -> Box<dyn VolumeReadStream> {
    match archive_quarantine(state, source_volume) {
        Some(mark) => mark.on_stream(stream),
        None => stream,
    }
}

/// Puts the archive's quarantine on `created`, a folder this operation just made
/// on `dest_volume`. A no-op unless the source is a quarantined archive; a
/// destination that stores no xattrs answers `NotApplicable`.
pub(super) async fn quarantine_created_folder(
    state: &WriteOperationState,
    source_volume: &Arc<dyn Volume>,
    dest_volume: &Arc<dyn Volume>,
    created: &AppPath,
) {
    if DownloadMark::GOES_ON_FOLDERS
        && let Some(mark) = archive_quarantine(state, source_volume)
    {
        mark.put_on(&**dest_volume, created).await;
    }
}

/// Puts the archive's quarantine on `packed`, a new archive on `dest_volume` that Compress made
/// of what's inside `source_volume`: its entries carry no xattrs of theirs, so what comes out of
/// it later has only this one to go by.
pub(crate) async fn quarantine_packed_archive(
    state: &WriteOperationState,
    source_volume: &Arc<dyn Volume>,
    dest_volume: &Arc<dyn Volume>,
    packed: &AppPath,
) {
    if let Some(mark) = archive_quarantine(state, source_volume) {
        mark.put_on(&**dest_volume, packed).await;
    }
}

/// Puts the archive's quarantine in place of any quarantine `xattrs` carry, when
/// `source_volume` is a quarantined archive: a folder's set
/// from its AppleDouble sidecar is the archive AUTHOR's word, and a forged value
/// could claim the user already approved what's inside. A set with no
/// quarantine is left alone (the folder got the archive's at creation).
pub(super) fn keep_archive_quarantine(
    state: &WriteOperationState,
    source_volume: &Arc<dyn Volume>,
    xattrs: &mut [Xattr],
) {
    if xattrs
        .iter()
        .any(|xattr| cmdr_fs::metadata::is_download_mark(&xattr.name))
        && let Some(mark) = archive_quarantine(state, source_volume)
    {
        mark.replaces_any_in(xattrs);
    }
}

/// The quarantine of the local archive `source_volume` reads from, or `None` when
/// it isn't an archive, sits on a remote parent, or carries none.
///
/// Read once per operation and cached on `state`, keyed by the archive's path, so
/// an operation that somehow read from a second archive asks that one itself
/// instead of inheriting the first one's answer.
fn archive_quarantine(state: &WriteOperationState, source_volume: &Arc<dyn Volume>) -> Option<DownloadMark> {
    let archive = source_volume.local_backing_file()?;
    let (read_for, mark) = state
        .extract_quarantine
        .get_or_init(|| (archive.to_owned(), DownloadMark::of(&**source_volume)));
    if **read_for == *archive {
        mark.clone()
    } else {
        DownloadMark::of(&**source_volume)
    }
}
