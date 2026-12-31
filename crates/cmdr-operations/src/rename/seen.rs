//! How an item looked when a person was asked about replacing it ([`SeenItem`]), so that the replace
//! can tell whether the name still holds that one. `../../DETAILS.md` § "The item a replace was asked about".

use std::path::Path;

use cmdr_fs::app_path::AppPath;
use cmdr_fs::volume::{Volume, VolumeError, VolumeId};

use crate::host::EngineHost;
use crate::mounted_dates::MountedDates;
use crate::mutation_error::MutationError;
use crate::node_id::NodeId;

/// One look at an item: its kind, its size, its date, and whatever numbers it on its drive. Two equal
/// ones are the same item, untouched, as far as the drive can say.
///
/// Text, because it goes to the question on screen and back. ❗ Good for one question: a phone numbers
/// its files anew on every connection, and the text's form is nobody's contract.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct SeenItem(String);

impl SeenItem {
    /// What a question got to show, as [`Self::into_text`] gave it.
    pub(crate) fn from_text(text: impl Into<String>) -> Self {
        Self(text.into())
    }

    /// The look for an item that couldn't be read: like no later one, so the person is asked again.
    pub(crate) fn unread() -> Self {
        Self(String::new())
    }

    pub(crate) fn into_text(self) -> String {
        self.0
    }

    /// The item at `path` on `volume`, asked of the drive now. A local disk's own `lstat` says more than
    /// its row does: a date finer than a second, and which file it is. ❗ Asked under the volume's own
    /// root: a path from there, taken for one of the whole disk, finds nothing and reads as gone.
    pub(crate) async fn at(host: &EngineHost, volume: &dyn Volume, path: &AppPath) -> Result<Self, VolumeError> {
        if volume.supports_local_fs_access()
            && let Ok(native) = crate::wire_paths::start_native_on(volume, path)
        {
            let look = move || Self::of_local(&native).map_err(|error| VolumeError::from_io_at(&error, &native));
            let unfinished = |_| {
                let error = std::io::Error::other("the look at the item didn't finish");
                Err(VolumeError::from_io_at(&error, &*path.wire()))
            };
            return host.runtime().spawn_blocking(look).await.unwrap_or_else(unfinished);
        }
        let entry = volume.fresh_metadata(path).await?;
        let size = entry.size.filter(|_| !entry.is_directory);
        Ok(Self(format!(
            "{:?}",
            (
                (entry.is_directory, entry.is_symlink),
                size,
                entry.modified_at,
                (entry.inode, entry.node_id),
                entry.version
            )
        )))
    }

    /// The item at `path` on a local disk, the link itself for a link. Blocking.
    pub(crate) fn of_local(path: &Path) -> std::io::Result<Self> {
        // A mounted share shows the server's own date only once the file was opened.
        let _ = MountedDates::default().settle(path);
        let metadata = cmdr_fs::disk::symlink_metadata(path)?;
        let size = (!metadata.is_dir()).then_some(metadata.len());
        Ok(Self(format!(
            "{:?}",
            (
                metadata.file_type(),
                size,
                metadata.modified().ok(),
                NodeId::of_stat(path, &metadata)
            )
        )))
    }
}

/// Whether the rename may replace what holds its new name, and which item a person agreed to lose.
pub(super) struct Replacing {
    pub(super) force: bool,
    pub(super) asked_about: Option<SeenItem>,
}

impl Replacing {
    /// Refuses a confirmed replace whose name holds another item than the one agreed to. A free name is
    /// fine: the rename then takes it without replacing anything.
    pub(super) async fn refuse_another_item(
        &self,
        host: &EngineHost,
        volume_id: &VolumeId,
        to: &AppPath,
    ) -> Result<(), MutationError> {
        let (true, Some(asked_about)) = (self.force, &self.asked_about) else {
            return Ok(());
        };
        let Some(volume) = host.volumes().get(volume_id) else {
            return Ok(());
        };
        match SeenItem::at(host, volume.as_ref(), to).await {
            Ok(now) if now == *asked_about => Ok(()),
            Ok(_) => Err(MutationError::ReplacesAnotherItem {
                name: super::app_name_of(to),
            }),
            Err(VolumeError::NotFound(_)) => Ok(()),
            Err(error) => Err(MutationError::Volume { error }),
        }
    }
}
