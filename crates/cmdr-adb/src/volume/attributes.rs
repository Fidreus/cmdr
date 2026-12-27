//! A file's mode, read with the sync service's `STAT` and written with the shell's `chmod`: what a
//! file edited in the person's own app keeps when it's saved back.
//!
//! ❗ No "Change attributes" (`Volume::uniform_attribute_model` stays `None`): shared storage, where
//! nearly every file a person has lives, serves one mode for all of them and takes no other.
//!
//! `chmod` follows a link, so the write stats first and refuses one, as SFTP's does.

use cmdr_fs::app_path::AppPath;
use cmdr_fs::metadata::{AttributeRefusal, AttributeState, AttributeWriteError, DosAttributes, OwnerIds, UserFlags};
use cmdr_fs::volume::{EntryKind, VolumeError};

use super::AdbVolume;
use crate::sync::{SyncEntryKind, SyncStat};

impl AdbVolume {
    /// What the item at `path` itself wears: one `STAT`.
    pub(super) async fn read_attributes_impl(&self, path: &AppPath) -> Result<AttributeState, VolumeError> {
        let device = self.to_device_path(path)?;
        let stat = self.stat_itself(&device).await?;
        Ok(state_of(&stat))
    }

    /// Lands `target`'s mode on the item at `path`: `STAT`, the guards, one `chmod`, and a `STAT`
    /// for what resulted, since shared storage may say yes and change nothing.
    pub(super) async fn write_attributes_impl(
        &self,
        path: &AppPath,
        target: &AttributeState,
    ) -> Result<AttributeState, AttributeWriteError> {
        let refused = |e: VolumeError| AttributeWriteError::untouched(AttributeRefusal::Volume(e));
        let current = self.read_attributes_impl(path).await.map_err(refused)?;
        let Some(mode) = current.mode_to_land(target)? else {
            return Ok(current);
        };
        let device = self.to_device_path(path).map_err(refused)?;
        self.shell_verb(&["chmod", &format!("{mode:04o}"), &device], &device)
            .await
            .map_err(refused)?;
        // The write landed; a re-read that fails leaves what was sent standing in.
        Ok(self.read_attributes_impl(path).await.unwrap_or(AttributeState {
            mode: Some(mode),
            ..current
        }))
    }
}

fn state_of(stat: &SyncStat) -> AttributeState {
    AttributeState {
        mode: Some(stat.mode & 0o7777),
        flags: UserFlags::NONE,
        dos: DosAttributes::NONE,
        kind: match stat.kind() {
            SyncEntryKind::Directory => EntryKind::Directory,
            SyncEntryKind::Symlink => EntryKind::Symlink,
            SyncEntryKind::File | SyncEntryKind::Other => EntryKind::File,
        },
        has_acl: false,
        system_locked: false,
        identity: None,
        owner: stat.owner.map(|(user, group)| OwnerIds { user, group }),
    }
}
