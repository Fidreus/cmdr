//! "Change attributes" on an export: the mode, read off a fresh `LOOKUP` and written with a
//! guarded `SETATTR` on the handle that `LOOKUP` answered.
//!
//! ❗ Three rules, each a data-safety one:
//! - **The handle comes from a fresh `LOOKUP` in the `dir_for_mutation` parent**, ❌ never a
//!   cached leaf handle. `LOOKUP` doesn't follow a link at the end, so its `file_type` says
//!   whether the name is a link, and the handle pins that object: the link check and the
//!   write hit the same node, with no window between them.
//! - **`SETATTR` carries the mode alone, guarded by the `ctime` the `LOOKUP` read**: the server
//!   refuses a write to an item changed since with `NFS3ERR_NOT_SYNC`, which answers
//!   [`AttributeRefusal::NotTheScannedItem`].
//! - **A refusal is the server's, typed from its number** ([`attribute_refusal`]). ❌ Not
//!   `copy.rs::set_attrs`, which logs and swallows it (a copy's metadata is best effort).
//!
//! `DETAILS.md` § "Changing attributes".

use cmdr_fs::app_path::AppPath;
use cmdr_fs::metadata::{
    AttributeRefusal, AttributeState, AttributeWriteError, DosAttributes, MODE_BITS, OwnerIds, UserFlags,
};
use cmdr_fs::os_error::OsErrorClass;
use cmdr_fs::volume::VolumeError;

use super::NfsVolume;
use super::mapping::{entry_kind, node_of};
use super::paths::wire_name;
use super::reconnect::NfsClient;
use crate::errors::map_nfs_error;
use crate::proto::nfs3::{Fattr3, FileHandle, NfsError, NfsStat3, Sattr3};

impl NfsVolume {
    /// What the item at `path` itself wears, off a fresh `LOOKUP` (a link answers as the link).
    pub(super) async fn read_attributes_impl(&self, path: &AppPath) -> Result<AttributeState, VolumeError> {
        let remote = self.to_remote_path(path)?;
        let client = self.client().await?;
        let (_, attrs) = self.item_for_attributes(&client, &remote).await?;
        Ok(state_of(&attrs))
    }

    /// Lands `target`'s mode on the item at `path`: `LOOKUP`, the shared guards, one guarded
    /// `SETATTR` on that handle, and its post-op attributes for what resulted. One step, so a
    /// refusal leaves the item untouched.
    pub(super) async fn write_attributes_impl(
        &self,
        path: &AppPath,
        target: &AttributeState,
    ) -> Result<AttributeState, AttributeWriteError> {
        let refused = |e: VolumeError| AttributeWriteError::untouched(AttributeRefusal::Volume(e));
        let remote = self.to_remote_path(path).map_err(refused)?;
        let client = self.client().await.map_err(refused)?;
        let (handle, attrs) = self.item_for_attributes(&client, &remote).await.map_err(refused)?;
        let current = state_of(&attrs);
        let Some(mode) = current.mode_to_land(target)? else {
            return Ok(current);
        };
        let sattr = Sattr3 {
            mode: Some(mode),
            ..Sattr3::default()
        };
        let wcc = client
            .nfs
            .setattr(&handle, &sattr, Some(attrs.ctime))
            .await
            .map_err(|err| AttributeWriteError::untouched(attribute_refusal(&err, &remote)))?;
        let after = match wcc.after {
            Some(after) => Some(after),
            None => client.nfs.getattr(&handle).await.ok(),
        };
        // The write landed; with no attributes to read back, what was sent stands in.
        Ok(after.map_or(
            AttributeState {
                mode: Some(mode),
                ..current
            },
            |after| state_of(&after),
        ))
    }

    /// Gives the file at `path` to `owner`: the group first, which its owner may change to one of
    /// their own, then the user, which only root may. A `SETATTR` each, so a server that refuses the
    /// second still takes the first. A refusal leaves that half as it is; the answer says.
    pub(super) async fn write_owner_impl(
        &self,
        path: &AppPath,
        owner: OwnerIds,
    ) -> Result<AttributeState, VolumeError> {
        let remote = self.to_remote_path(path)?;
        let client = self.client().await?;
        let (handle, attrs) = self.item_for_attributes(&client, &remote).await?;
        let mut halves = Vec::new();
        if attrs.gid != owner.group {
            halves.push(Sattr3 {
                gid: Some(owner.group),
                ..Sattr3::default()
            });
        }
        if attrs.uid != owner.user {
            halves.push(Sattr3 {
                uid: Some(owner.user),
                ..Sattr3::default()
            });
        }
        for half in &halves {
            match client.nfs.setattr(&handle, half, None).await {
                Ok(_) => {}
                Err(err) => {
                    let error = map_nfs_error(&err, &remote);
                    if error.transport_fault().is_some() {
                        return Err(error);
                    }
                }
            }
        }
        let now = client.nfs.getattr(&handle).await;
        now.map(|now| state_of(&now))
            .map_err(|err| map_nfs_error(&err, &remote))
    }

    /// The handle and attributes of the item at `remote`, never through a link at the end:
    /// the export root's own, else a fresh `LOOKUP` in the proven parent.
    async fn item_for_attributes(&self, client: &NfsClient, remote: &str) -> Result<(FileHandle, Fattr3), VolumeError> {
        if remote == "/" {
            let attrs = client
                .nfs
                .getattr(&client.root)
                .await
                .map_err(|err| map_nfs_error(&err, remote))?;
            return Ok((client.root.clone(), attrs));
        }
        let (dir, name) = self.parent_for_mutation(client, remote).await?;
        let found = client
            .nfs
            .lookup(&dir.handle, &wire_name(name))
            .await
            .map_err(|err| map_nfs_error(&err, remote))?;
        let attrs = match found.attributes {
            Some(attrs) => attrs,
            None => client
                .nfs
                .getattr(&found.handle)
                .await
                .map_err(|err| map_nfs_error(&err, remote))?,
        };
        Ok((found.handle, attrs))
    }
}

/// A refused `SETATTR`, typed from the server's number before the general fold, which reads
/// both of these differently:
/// - `NFS3ERR_NOT_SYNC`: the guard's `ctime` moved, so the item isn't the one read.
/// - `NFS3ERR_PERM`: on a `SETATTR` it's "not the owner" (RFC 1813), so it carries the OS's
///   own "not permitted" class, which the engine counts as not the owner. The general fold
///   carries no class: elsewhere it's also a `secure` export refusing the port.
pub(super) fn attribute_refusal(err: &NfsError, path: &str) -> AttributeRefusal {
    match err {
        NfsError::Status(NfsStat3::NotSync) => AttributeRefusal::NotTheScannedItem,
        NfsError::Status(NfsStat3::Perm) => AttributeRefusal::Volume(VolumeError::PermissionDenied {
            path: path.to_string(),
            raw_os_error: OsErrorClass::NotPermitted.host_code(),
        }),
        _ => AttributeRefusal::Volume(map_nfs_error(err, path)),
    }
}

/// `fattr3` as attributes: the mode, no flags or DOS attributes, the node it names.
fn state_of(attrs: &Fattr3) -> AttributeState {
    AttributeState {
        mode: Some(attrs.mode & MODE_BITS),
        flags: UserFlags::NONE,
        dos: DosAttributes::NONE,
        kind: entry_kind(attrs),
        has_acl: false,
        system_locked: false,
        identity: Some(node_of(attrs)),
        owner: Some(OwnerIds {
            user: attrs.uid,
            group: attrs.gid,
        }),
    }
}

#[cfg(test)]
#[path = "attributes_test.rs"]
mod tests;
