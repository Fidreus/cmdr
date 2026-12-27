//! Files inside a zip, on a local disk or a server: which of them open through a working copy, each
//! save going back into the zip (`crates/cmdr-operations/DETAILS.md` § "A file inside a zip").
//!
//! Only what the zip edit engine can write: a zip or a document that is one (`.docx`), right on a
//! drive. ❌ Never a tar, a 7z, a RAR, a zip inside another archive, `.git` history, or a backup's
//! snapshot: those keep the answers they had.

use cmdr_archive::ArchiveVolume;
use cmdr_fs::app_path::{AppName, AppPath, AppPathBuf, PathArithmetic as _};
use cmdr_fs::archive_format::{
    ArchiveFormat, NameVerdict, archive_boundary_candidate_at, archive_name_verdict, has_supported_archive_extension,
};
use cmdr_fs::volume::Volume;

use super::ServerFile;
use crate::volume_registry::{VolumeManager, app_path_routes_over_its_parent};

/// The archive `path` is inside, by name.
pub(super) fn archive_of(path: &AppPath) -> Option<AppPathBuf> {
    let (archive, inner) = archive_boundary_candidate_at(path)?;
    (!inner.is_empty()).then_some(archive)
}

pub(super) fn is_inside_an_archive(path: &AppPath) -> bool {
    archive_of(path).is_some()
}

/// Whether the names in `path` allow a save into the archive around it. Pure text.
pub(super) fn may_take_saves(path: &AppPath) -> bool {
    let Some((archive, inner)) = archive_boundary_candidate_at(path).filter(|(_, inner)| !inner.is_empty()) else {
        return false;
    };
    // The archive has to be a file of its drive's own.
    if app_path_routes_over_its_parent(&archive) || !may_be_a_zip(&archive) {
        return false;
    }
    // A file in an archive inside this one. The last name is the file itself: a `.docx` in a zip opens.
    let mut names: Vec<&str> = inner.names().collect();
    names.pop();
    !names.into_iter().any(has_supported_archive_extension)
}

fn verdict(archive: &AppPath) -> Option<NameVerdict> {
    archive_name_verdict(&archive.file_name().and_then(AppName::native_text)?)
}

fn may_be_a_zip(archive: &AppPath) -> bool {
    match verdict(archive) {
        Some(NameVerdict::Known(format)) => is_zip(format),
        Some(NameVerdict::Added(_)) => true,
        None => false,
    }
}

fn is_zip(format: ArchiveFormat) -> bool {
    matches!(format, ArchiveFormat::Zip | ArchiveFormat::Ooxml)
}

/// Whether the drive holding the zip can take the new one: a disk of this computer, a share it has
/// mounted, or a server whose own files open this way.
pub(super) fn drive_takes_saves(drive: &dyn Volume) -> bool {
    let is_at_hand = drive.supports_local_fs_access() || drive.paths_are_os_visible();
    drive.is_writable() && (is_at_hand || drive.opens_by_working_copy())
}

/// Whether the archive around `file` is a zip, for one named by an extension the person added: only its
/// bytes say. Every other file passes, one in no archive included.
pub(super) async fn is_a_zip(volumes: &VolumeManager, file: &ServerFile) -> bool {
    let Some(archive) = archive_of(&file.path) else {
        return true;
    };
    match verdict(&archive) {
        Some(NameVerdict::Added(_)) => {
            let resolved = volumes.resolve(&file.volume_id, &file.path).await;
            let volume = resolved.volume.as_ref();
            let archive = volume.and_then(|volume| volume.as_any().downcast_ref::<ArchiveVolume>());
            archive.is_some_and(|archive| is_zip(archive.format()))
        }
        _ => true,
    }
}

pub(super) async fn can_be_saved_back(volumes: &VolumeManager, file: &ServerFile) -> bool {
    if !is_inside_an_archive(&file.path) {
        return true;
    }
    if !is_a_zip(volumes, file).await {
        return false;
    }
    let resolved = volumes.resolve(&file.volume_id, &file.path).await;
    let Some(volume) = resolved.volume else { return false };
    let looked = cmdr_operations::OriginalLook::at(&*volume, &file.path).await;
    looked.is_ok_and(|(look, _)| look.has_checksum())
}
