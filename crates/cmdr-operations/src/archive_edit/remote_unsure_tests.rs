//! What nobody can tell about a changed zip on a server is said, whichever kind of server it is.

use std::future::Future;
use std::path::PathBuf;
use std::pin::Pin;
use std::sync::Arc;
use std::time::Duration;

use cmdr_fs::app_path;
use cmdr_fs::app_path::AppPath;
use cmdr_fs::ignore_poison::IgnorePoison;
use cmdr_fs::metadata::AttributeState;
use cmdr_fs::volume::{InMemoryVolume, SavedAccess, Volume, VolumeError};

use super::remote_test_support::{build_zip, run_add_edit_on};
use crate::testing::TestOperations;
use crate::types::KeptLeftover;

/// A server that shows no attributes of the zip.
struct SaysNothingOfTheZip {
    inner: Arc<InMemoryVolume>,
}

crate::forward_volume_methods!(impl Volume for SaysNothingOfTheZip, inner => every_other_method {
    fn as_any(&self) -> &dyn std::any::Any {
        self
    }
    fn read_attributes<'a>(
        &'a self,
        path: &'a AppPath,
    ) -> Pin<Box<dyn Future<Output = Result<AttributeState, VolumeError>> + Send + 'a>> {
        Box::pin(async move { Err(VolumeError::PermissionDenied { path: path.wire().into_owned(), raw_os_error: None }) })
    }
});

/// ❗ A change to a zip is no edited file with a row in the list, so what nobody can tell about who may
/// open the new zip is said here, once. On a share and on an object store alike.
#[tokio::test]
async fn a_zip_that_may_be_open_to_others_now_is_said_once() {
    let share = || InMemoryVolume::new("Testnas");
    let store = || share().with_whole_publish();
    let zip = PathBuf::from("/zips/site.zip");
    let plain = |volume: InMemoryVolume| Arc::new(volume);
    for (what, volume, says_nothing, heard) in [
        ("a share", plain(share().with_access(SavedAccess::Unsure)), false, 1),
        ("a store", plain(store().with_access(SavedAccess::Unsure)), false, 1),
        (
            "no attributes",
            plain(share().with_access(SavedAccess::Unsure)),
            true,
            1,
        ),
        ("no attributes, and no lists", plain(share()), true, 1),
        (
            "no attributes, and the list is sure",
            plain(share().with_access(SavedAccess::Kept)),
            true,
            0,
        ),
        ("kept", plain(share().with_access(SavedAccess::Kept)), false, 0),
        ("neither", plain(share()), false, 0),
    ] {
        volume.create_directory(app_path!("/zips")).await.expect("folder");
        let bytes = build_zip(&[("keep.txt", b"keep me")]);
        volume
            .create_file(app_path!("/zips/site.zip"), &bytes)
            .await
            .expect("zip");
        let engine = TestOperations::new();
        let state = Arc::new(engine.new_operation_state(Duration::from_millis(50)));
        let parent: Arc<dyn Volume> = match says_nothing {
            true => Arc::new(SaysNothingOfTheZip { inner: volume }),
            false => volume,
        };
        assert!(run_add_edit_on(parent, zip.clone(), state).await, "{what}");
        let said = engine.events().leftovers_kept.lock_ignore_poison().clone();
        assert_eq!(said.len(), heard, "{what}: {said:?}");
        for notice in said {
            assert_eq!(notice.volume_name, "Testnas", "{what}");
            let name = "site.zip".to_owned();
            assert_eq!(notice.kept, KeptLeftover::AttributesUnsure { name }, "{what}");
        }
    }
}
