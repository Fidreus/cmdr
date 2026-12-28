//! An undo on a phone, which answers a stat from a listing it may have remembered for a few seconds. Whatever
//! decides a delete for good asks about the file itself, so a save a moment ago counts.

use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;

use cmdr_fs::app_path;
use cmdr_fs::app_path::{AppPath, PathArithmetic};
use cmdr_fs::entry::FileEntry;
use cmdr_fs::testing::test_volume_id;
use cmdr_fs::volume::{InMemoryVolume, RoutedKind, Volume, VolumeError};
use cmdr_operation_log::types::{OpKind, RollbackState, SkipReason};

use super::test_support::*;
use crate::remembering_phone_test_support::RememberingPhone;

const PHOTO: &str = "/DCIM/a.jpg";
const COPY: &str = "/photos/a.jpg";

/// What somebody does to a file on the phone right after it was listed.
#[derive(Clone, Copy, Debug)]
enum Meanwhile {
    Nothing,
    /// As long as it was.
    Saved,
    Deleted,
}

/// A copy of [`PHOTO`] to [`COPY`], one of the two on a phone that has the folder of its file listed.
async fn undone(phone_holds: &'static AppPath, meanwhile: Meanwhile) -> (Option<SkipReason>, bool) {
    let rig = Rig::new();
    let mut disk = None;
    for (id, path) in [("card", PHOTO), ("disk", COPY)] {
        let volume = Arc::new(InMemoryVolume::new(id));
        put(&volume, path, b"photo").await;
        if path == &*phone_holds.wire() {
            let phone = RememberingPhone::over(Arc::clone(&volume));
            phone.remember(phone_holds.parent().expect("in a folder")).await;
            match meanwhile {
                Meanwhile::Nothing => {}
                Meanwhile::Saved => volume.replace_file_from_outside(phone_holds, b"PHOTO".to_vec(), SEEDED_AT + 60),
                Meanwhile::Deleted => volume.delete(phone_holds).await.expect("goes"),
            }
            rig.vm.register(&test_volume_id(id), phone);
        } else {
            rig.register(id, Arc::clone(&volume));
        }
        disk = Some(volume);
    }
    rig.seed(
        "op",
        OpKind::Copy,
        "card",
        Some("disk"),
        RollbackState::Rollbackable,
        vec![file_unit(0, "card", PHOTO, "disk", COPY, 5)],
    );

    let report = rig.rollback("op").await;

    let kept = exists(&disk.expect("registered last"), COPY).await;
    (report.skips.first().map(|skip| skip.reason), kept)
}

#[tokio::test]
async fn undoing_a_copy_onto_a_phone_keeps_a_copy_saved_a_moment_ago() {
    let copy = app_path!("/photos/a.jpg");
    assert_eq!(undone(copy, Meanwhile::Saved).await, (Some(SkipReason::Drift), true));
    assert_eq!(undone(copy, Meanwhile::Nothing).await, (None, false));
}

/// The copy may be the only one left, or the only one with the old bytes.
#[tokio::test]
async fn undoing_a_copy_off_a_phone_keeps_it_when_the_original_went_a_moment_ago() {
    let original = app_path!("/DCIM/a.jpg");
    for meanwhile in [Meanwhile::Saved, Meanwhile::Deleted] {
        assert_eq!(
            undone(original, meanwhile).await,
            (Some(SkipReason::OriginalGone), true),
            "{meanwhile:?}"
        );
    }
    assert_eq!(undone(original, Meanwhile::Nothing).await, (None, false));
}

/// What an archive on the phone holds, listed with no sizes, as a bare `.gz` is: only the archive file's own
/// date can say that it's the same one.
struct Inside {
    inner: Arc<InMemoryVolume>,
}

crate::forward_volume_methods!(impl Volume for Inside, inner => every_other_method {
    fn as_any(&self) -> &dyn std::any::Any {
        self
    }
    fn root(&self) -> &AppPath {
        app_path!("/DCIM/old.gz")
    }
    fn routes_over_a_parent(&self) -> bool {
        true
    }
    fn get_metadata<'a>(
        &'a self,
        path: &'a AppPath,
    ) -> Pin<Box<dyn Future<Output = Result<FileEntry, VolumeError>> + Send + 'a>> {
        Box::pin(async move {
            let mut row = self.inner.get_metadata(path).await?;
            row.size = None;
            Ok(row)
        })
    }
});

#[tokio::test]
async fn undoing_an_extract_keeps_it_when_its_archive_on_the_phone_was_replaced_a_moment_ago() {
    const INSIDE: &str = "/DCIM/old.gz/a.jpg";
    let archive = app_path!("/DCIM/old.gz");
    for (replaced, kept) in [(true, Some(SkipReason::UnverifiablePrecondition)), (false, None)] {
        let rig = Rig::new();
        let card = Arc::new(InMemoryVolume::new("Card"));
        put(&card, "/DCIM/old.gz", b"packed").await;
        let phone = RememberingPhone::over(Arc::clone(&card));
        phone.remember(app_path!("/DCIM")).await;
        if replaced {
            card.replace_file_from_outside(archive, b"PACKED".to_vec(), MT + 60);
        }
        rig.vm.register(&test_volume_id("card"), phone);
        let inside = Arc::new(InMemoryVolume::new("Inside"));
        put(&inside, INSIDE, b"photo").await;
        rig.vm
            .route(archive, RoutedKind::Archive, Arc::new(Inside { inner: inside }));
        let disk = Arc::new(InMemoryVolume::new("Disk"));
        put(&disk, COPY, b"photo").await;
        rig.register("disk", Arc::clone(&disk));
        rig.seed(
            "op",
            OpKind::Copy,
            "card",
            Some("disk"),
            RollbackState::Rollbackable,
            vec![file_unit(0, "card", INSIDE, "disk", COPY, 5)],
        );

        let report = rig.rollback("op").await;

        assert_eq!(report.skips.first().map(|skip| skip.reason), kept, "{report:?}");
        assert_eq!(exists(&disk, COPY).await, replaced, "{report:?}");
    }
}
