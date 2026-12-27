//! "Change attributes" on a server: the mode, read with `LSTAT` and written with a
//! `SETSTAT` that carries the permissions and nothing else. And whose a file is, for one Cmdr made
//! in place of another (`write_owner_impl`).
//!
//! ❗ `SETSTAT` takes a path and the server's `chmod` follows a link there, so the write
//! `LSTAT`s first and refuses a link before sending anything. What's left is the window
//! between the two round trips: OpenSSH's `lsetstat@openssh.com` would close it, and
//! `openssh-sftp-client` 0.15 doesn't send it. ❌ Not `File::set_permissions` (`FSETSTAT`)
//! either: the open follows a link too, and needs a read a `000` file refuses.
//! `DETAILS.md` § "Changing attributes".

use cmdr_fs::app_path::AppPath;
use cmdr_fs::metadata::{AttributeRefusal, AttributeState, AttributeWriteError, DosAttributes, OwnerIds, UserFlags};
use cmdr_fs::volume::{EntryKind, VolumeError};
use openssh_sftp_client::metadata::{MetaData, MetaDataBuilder, Permissions};

use super::SftpVolume;
use super::mapping::permission_bits;
use crate::errors::map_sftp_error;

impl SftpVolume {
    /// What the item at `path` itself wears: one `LSTAT`.
    pub(super) async fn read_attributes_impl(&self, path: &AppPath) -> Result<AttributeState, VolumeError> {
        let remote = self.to_remote_path(path)?;
        let session = self.clone_session().await?;
        let meta = session
            .sftp()
            .fs()
            .symlink_metadata(&remote)
            .await
            .map_err(|e| map_sftp_error(&e, remote.spelled()))?;
        Ok(state_of(&meta))
    }

    /// Lands `target`'s mode on the item at `path`: `LSTAT`, the guards, one `SETSTAT`, and
    /// an `LSTAT` for what resulted. One step, so a refusal leaves the item untouched.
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
        let remote = self.to_remote_path(path).map_err(refused)?;
        let session = self.clone_session().await.map_err(refused)?;
        let attrs = MetaDataBuilder::new()
            .permissions(Permissions::from(mode as u16))
            .create();
        session
            .sftp()
            .fs()
            .set_metadata(&remote, attrs)
            .await
            .map_err(|e| refused(map_sftp_error(&e, remote.spelled())))?;
        // The write landed; a re-read that fails leaves what was sent standing in.
        Ok(self.read_attributes_impl(path).await.unwrap_or(AttributeState {
            mode: Some(mode),
            ..current
        }))
    }

    /// Gives the file at `path` to `owner`: the group first, which its owner may change to one of
    /// their own, then the user, which only root may. SFTP v3 sends both ids in one, so each step
    /// repeats the half it leaves alone, and a server that refuses the second still takes the
    /// first. A refusal leaves that half as it is; the answer says.
    ///
    /// ❗ `SETSTAT` follows a link, so an item that isn't a file is left alone.
    pub(super) async fn write_owner_impl(
        &self,
        path: &AppPath,
        owner: OwnerIds,
    ) -> Result<AttributeState, VolumeError> {
        let mut now = self.read_attributes_impl(path).await?;
        let Some(current) = now.owner.filter(|_| now.kind == EntryKind::File) else {
            return Ok(now);
        };
        let remote = self.to_remote_path(path)?;
        let session = self.clone_session().await?;
        let group_only = OwnerIds {
            group: owner.group,
            ..current
        };
        let steps = [Some(group_only), Some(owner).filter(|owner| owner.user != current.user)];
        for step in steps.into_iter().flatten().filter(|step| *step != current) {
            let attrs = MetaDataBuilder::new().id((step.user, step.group)).create();
            match session.sftp().fs().set_metadata(&remote, attrs).await {
                Ok(()) => {}
                Err(e) => {
                    let error = map_sftp_error(&e, remote.spelled());
                    if error.transport_fault().is_some() {
                        return Err(error);
                    }
                }
            }
            now = self.read_attributes_impl(path).await?;
        }
        Ok(now)
    }
}

/// An `LSTAT` answer as attributes: the mode, no flags or DOS attributes, no node number
/// (SFTP v3 attrs carry none).
pub(super) fn state_of(meta: &MetaData) -> AttributeState {
    let kind = match meta.file_type() {
        Some(t) if t.is_symlink() => EntryKind::Symlink,
        Some(t) if t.is_dir() => EntryKind::Directory,
        _ => EntryKind::File,
    };
    AttributeState {
        mode: meta.permissions().map(permission_bits),
        flags: UserFlags::NONE,
        dos: DosAttributes::NONE,
        kind,
        has_acl: false,
        system_locked: false,
        identity: None,
        owner: meta.uid().zip(meta.gid()).map(|(user, group)| OwnerIds { user, group }),
    }
}
