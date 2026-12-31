//! Taking a staged temp off a volume, also when a folder above it has another name by now.
//!
//! A `NotFound` for a temp usually means it's gone. But when somebody renamed the folder while a file was
//! on its way in, or a synchronize run moved a half-replaced folder to ` (unfinished)`, the temp went along,
//! and forgetting it there would leave it for good.
//!
//! ❗ Only the temp itself is ever looked for, by its whole name: the UUID in it is this app's own, so a file
//! wearing it is what this app wrote, wherever it is. ❌ Never anything that only looks like a temp.

use cmdr_fs::app_path::{AppPath, AppPathBuf, PathArithmetic};
use cmdr_fs::entry::FileEntry;
use cmdr_fs::log_private::LogPrivate;
use cmdr_fs::staging::STAGING_TEMP_MARKER;
use cmdr_fs::volume::{EntryKind, Volume, VolumeError};

use super::unique_name::unfinished_sibling_app;

/// How many folders beside a missing one are asked, the last changed first: writing the temp changed the
/// one it's in.
const FOLDERS_TO_ASK: usize = 64;

/// Deletes `temp`, a name this app minted and wrote under, where it is now. When a folder on its way is
/// gone, that folder is looked for among those beside it.
///
/// # Errors
///
/// `NotFound` when it's nowhere to be found, and otherwise what refused the delete or cut the search off.
pub(crate) async fn delete_temp(volume: &dyn Volume, temp: &AppPath) -> Result<(), VolumeError> {
    match volume.delete(temp).await {
        Err(VolumeError::NotFound(at)) => match under_a_renamed_folder(volume, temp).await? {
            Some(there) => delete_there(volume, &there).await,
            None => Err(VolumeError::NotFound(at)),
        },
        answer => answer,
    }
}

/// [`delete_temp`] once its operation is over, or a run later: the temp may also be in the
/// ` (unfinished)` part of a folder that has its name back.
pub(crate) async fn delete_left_temp(volume: &dyn Volume, temp: &AppPath) -> Result<(), VolumeError> {
    match delete_temp(volume, temp).await {
        Err(VolumeError::NotFound(at)) => match in_an_unfinished_folder(volume, temp).await? {
            Some(there) => delete_there(volume, &there).await,
            None => Err(VolumeError::NotFound(at)),
        },
        answer => answer,
    }
}

async fn delete_there(volume: &dyn Volume, there: &AppPath) -> Result<(), VolumeError> {
    log::info!(
        target: "copy",
        "a staged partial went along with a renamed folder, removing it there: {}",
        LogPrivate::file_path(there),
    );
    volume.delete(there).await
}

/// Where `temp` is when a folder above it was renamed: under one of the folders beside the first one that's
/// missing.
async fn under_a_renamed_folder(volume: &dyn Volume, temp: &AppPath) -> Result<Option<AppPathBuf>, VolumeError> {
    let mut missing: Option<&AppPath> = None;
    let mut folder = temp.parent();
    while let Some(asked) = folder {
        // The volume's own root is there, whatever it says of itself: some have no entry for it.
        if asked == volume.root() || asked.parent().is_none() {
            break;
        }
        match kind_of(volume, asked).await? {
            Some(EntryKind::Directory) => break,
            // The temp was written through this link, to a folder below it that's missing now.
            Some(EntryKind::Symlink) if missing.is_some() => break,
            // A link or a file is nobody's renamed folder.
            Some(_) => return Ok(None),
            None => missing = Some(asked),
        }
        folder = asked.parent();
    }
    let (Some(beside), Some(missing)) = (folder, missing) else {
        return Ok(None);
    };
    let mut folders: Vec<FileEntry> = match volume.list_directory(beside, None).await {
        Ok(entries) => entries,
        Err(VolumeError::NotFound(_)) => return Ok(None),
        Err(error) => return Err(error),
    };
    folders.retain(|entry| EntryKind::of(entry) == EntryKind::Directory);
    folders.sort_by_key(|entry| std::cmp::Reverse(entry.modified_at));
    for candidate in folders.iter().take(FOLDERS_TO_ASK) {
        if let Some(there) = temp_under(volume, temp, missing, candidate.path.as_app_path()).await? {
            return Ok(Some(there));
        }
    }
    Ok(None)
}

/// Where `temp` is when a synchronize run moved a folder above it to its ` (unfinished)` name.
async fn in_an_unfinished_folder(volume: &dyn Volume, temp: &AppPath) -> Result<Option<AppPathBuf>, VolumeError> {
    let mut folder = temp.parent();
    while let Some(was) = folder.filter(|folder| folder.parent().is_some()) {
        if let Some(unfinished) = unfinished_sibling_app(was)
            && let Some(there) = temp_under(volume, temp, was, &unfinished).await?
        {
            return Ok(Some(there));
        }
        folder = was.parent();
    }
    Ok(None)
}

/// `temp` with `now` in the place of its folder `was`, if this app's file is there.
async fn temp_under(
    volume: &dyn Volume,
    temp: &AppPath,
    was: &AppPath,
    now: &AppPath,
) -> Result<Option<AppPathBuf>, VolumeError> {
    let is_ours = temp
        .file_name()
        .is_some_and(|name| name.wire().contains(STAGING_TEMP_MARKER));
    let there = temp.strip_prefix(was).and_then(|rest| now.join_relative(&rest).ok());
    let Some(there) = there.filter(|_| is_ours) else {
        return Ok(None);
    };
    // A link a transfer carries is made under a temp name too.
    let holds_it = matches!(
        kind_of(volume, &there).await?,
        Some(EntryKind::File | EntryKind::Symlink)
    );
    Ok(holds_it.then_some(there))
}

/// What's at `path`, `None` for nothing. ❗ `entry_kind`, ❌ never `get_metadata`: a server's stat may
/// follow a link, and a link's own temp then looks like the folder it leads to.
async fn kind_of(volume: &dyn Volume, path: &AppPath) -> Result<Option<EntryKind>, VolumeError> {
    match volume.entry_kind(path).await {
        Ok(kind) => Ok(Some(kind)),
        Err(VolumeError::NotFound(_)) => Ok(None),
        Err(error) => Err(error),
    }
}

#[cfg(test)]
#[path = "moved_temp_tests.rs"]
pub(crate) mod tests;
