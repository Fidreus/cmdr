//! What removing a folder may take: an empty one, and nothing else.

use crate::app_path::AppPath;
use crate::volume::{Volume, VolumeError};

/// [`Volume::delete`] handles ONE node, so a directory
/// that still holds anything is refused and left completely intact.
///
/// `dir` must already exist on `volume` and hold `child_name` directly inside
/// it. The assertion checks that precondition first, so a fixture that seeded
/// nothing can't pass by accident.
///
/// **Why this one is worth a shared assertion.** Real data-safety logic leans on
/// the refusal rather than on a check of its own: the same-volume move's
/// inside-out source cleanup keeps a skipped child's only copy purely by letting
/// the parent's delete fail, and rollback's created-dirs prune leaves a
/// directory standing for the same reason. A backend that quietly recurses turns
/// both of those into deletions of data the user asked to keep.
pub async fn assert_delete_leaves_a_non_empty_dir_intact(volume: &dyn Volume, dir: &AppPath, child_name: &str) {
    let before = volume
        .list_directory(dir, None)
        .await
        .unwrap_or_else(|e| panic!("fixture precondition: listing {} must work, got {e:?}", dir.wire()));
    assert!(
        before.iter().any(|e| e.name == child_name),
        "fixture precondition: {} must hold {child_name}, found {:?}",
        dir.wire(),
        before.iter().map(|e| &e.name).collect::<Vec<_>>()
    );

    let outcome = volume.delete(dir).await;
    assert!(
        outcome.is_err(),
        "delete of the non-empty directory {} must refuse; it returned Ok, so it recursed",
        dir.wire()
    );

    let after = volume
        .list_directory(dir, None)
        .await
        .unwrap_or_else(|e| panic!("the refused directory {} must still be listable, got {e:?}", dir.wire()));
    assert!(
        after.iter().any(|e| e.name == child_name),
        "a refused delete must destroy nothing, but {child_name} is gone from {}; found {:?}",
        dir.wire(),
        after.iter().map(|e| &e.name).collect::<Vec<_>>()
    );
}

/// `Volume::delete_directory`'s other half: a FILE that took the folder's name since the caller
/// walked it stays, and the answer is `NotFound`, since the folder is gone.
///
/// `file` must already exist on `volume`. Every caller removes a folder it listed earlier, a
/// synchronize run one that somebody reviewed a while ago, and nobody chose the file.
pub async fn assert_delete_directory_never_takes_a_file(volume: &dyn Volume, file: &AppPath) {
    let before = volume
        .get_metadata(file)
        .await
        .unwrap_or_else(|e| panic!("fixture precondition: {} must exist, got {e:?}", file.wire()));
    assert!(
        !before.is_directory,
        "fixture precondition: {} must be a file",
        file.wire()
    );

    let outcome = volume.delete_directory(file, None).await;
    assert!(
        matches!(outcome, Err(VolumeError::NotFound(_))),
        "{} is no folder, so there's none to remove; got {outcome:?}",
        file.wire()
    );
    let after = volume.get_metadata(file).await;
    assert!(
        matches!(&after, Ok(entry) if entry.size == before.size),
        "a folder's delete took the file at {}: {after:?}",
        file.wire()
    );
}
