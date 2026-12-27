//! "Change attributes" on a share: the four DOS attributes (Read-only, Hidden, System,
//! Archive), read with a `stat` and written by path in one SET_INFO.
//!
//! ❗ The rules, each a data-safety one:
//! - **The attribute word is read, modified, and written whole**: SET_INFO REPLACES every
//!   settable attribute, so the four go in beside the rest the item wears (`TEMPORARY`,
//!   `OFFLINE`, `NOT_CONTENT_INDEXED`), [`word_with_dos`]. smb2's `FileTimes::set_attributes`
//!   masks to what's settable and sends `NORMAL` for an empty word (0 means "don't change").
//! - **Never through a link.** The `stat` and the SET_INFO both open the link itself
//!   (`FILE_OPEN_REPARSE_POINT`, smb2 0.34+), and a link (`is_link()`) refuses before anything
//!   is sent. A DFS link to another share reads as a link too (one inside a link's target
//!   share as well), and a walk never enters one
//!   ([`SmbVolume::leads_to_another_drive_impl`]).
//! - **No notify here**: `set_basic_info_quietly`, since the caller notifies once per change.
//!
//! `DETAILS.md` § "Changing attributes".

use cmdr_fs::app_path::AppPath;
use cmdr_fs::file_identity::FileId;
use cmdr_fs::metadata::{
    AttributeModel, AttributeRefusal, AttributeState, AttributeWriteError, DosAttributes, UserFlags,
};
use cmdr_fs::volume::{EntryKind, VolumeError};
use smb2::client::Connection;
use smb2::client::tree::{FileInfo, Tree};

use super::SmbVolume;
use super::dfs_links::is_behind_dfs_link;
use super::session::SessionLease;
use super::state::SessionGeneration;

/// What a read found at a path.
enum Item {
    /// The folder is a DFS link to another share: a link, read as one, never followed.
    DfsLink,
    /// Anything else, as the share (or the link the path sits behind) describes it.
    Entry(FileInfo, Option<smb2::FileIdentity>),
}

impl SmbVolume {
    /// What the item at `path` itself wears: one `stat` (a link answers as the link).
    pub(super) async fn read_attributes_impl(&self, path: &AppPath) -> Result<AttributeState, VolumeError> {
        Ok(state_of(&self.read_item(path).await?))
    }

    /// Lands `target`'s DOS attributes on the item at `path`: `stat`, the shared guards, the
    /// item's whole word with the four replaced in one SET_INFO, and a `stat` for what
    /// resulted. One step, so a refusal leaves the item untouched.
    pub(super) async fn write_attributes_impl(
        &self,
        path: &AppPath,
        target: &AttributeState,
    ) -> Result<AttributeState, AttributeWriteError> {
        let refused = |e: VolumeError| AttributeWriteError::untouched(AttributeRefusal::Volume(e));
        let item = self.read_item(path).await.map_err(refused)?;
        let current = state_of(&item);
        if let Some(refusal) = current.refusal_before_writing(target, &AttributeModel::DOS) {
            return Err(AttributeWriteError::untouched(refusal));
        }
        let Item::Entry(info, _) = &item else {
            return Err(AttributeWriteError::untouched(AttributeRefusal::Link));
        };
        if target.dos == current.dos {
            return Ok(current);
        }
        let word = word_with_dos(info.attributes, target.dos);
        self.set_basic_info_quietly(path, smb2::FileTimes::new().set_attributes(word))
            .await
            .map_err(refused)?;
        // The write landed; a re-read that fails leaves what was sent standing in.
        Ok(self.read_attributes_impl(path).await.unwrap_or(AttributeState {
            dos: target.dos,
            ..current
        }))
    }

    /// Whether the folder at `path` is a DFS link to another share, at any depth of links:
    /// asked of the share's own tree, so free on a share that isn't a DFS one.
    pub(super) async fn leads_to_another_drive_impl(&self, path: &AppPath) -> Result<bool, VolumeError> {
        let smb_path = self.to_smb_path(path)?;
        let SessionLease {
            tree,
            mut conn,
            generation,
        } = self.clone_session().await?;
        if !tree.is_dfs {
            return Ok(false);
        }
        // Any other answer isn't a link's; a lost session funnels at the listing that follows.
        Ok(match tree.stat(&mut conn, &smb_path).await {
            Err(e) if is_behind_dfs_link(&e) => self.is_a_link_folder(generation, &tree, conn, &smb_path).await,
            _ => false,
        })
    }

    /// Whether `smb_path`, which `tree` refused as behind a DFS link, is a link's own folder:
    /// its parent answers on `tree`. A parent behind a link too means the path sits inside
    /// one, so the question moves to that link's target share, where a DFS root of its own
    /// can hold a further link (#2068). A share that won't say (no parent to ask, a referral
    /// that can't be had, a session gone, links nested past [`MAX_LINK_DEPTH`]) answers
    /// `true`: a wall, ❌ never a walk into another share on no evidence.
    async fn is_a_link_folder(
        &self,
        generation: SessionGeneration,
        tree: &Tree,
        conn: Connection,
        smb_path: &str,
    ) -> bool {
        let (mut tree, mut conn, mut path) = (tree.clone(), conn, smb_path.to_string());
        for _ in 0..MAX_LINK_DEPTH {
            let Some((parent, _)) = path.rsplit_once('/') else {
                return true;
            };
            if !matches!(tree.stat(&mut conn, parent).await, Err(e) if is_behind_dfs_link(&e)) {
                return true;
            }
            let Ok(Some((link, link_conn))) = self.inner.resolve_on_main(generation, &tree, &path).await else {
                return true;
            };
            if link.path.is_empty() {
                return true;
            }
            if !link.tree.is_dfs {
                return false;
            }
            (tree, conn, path) = (link.tree, link_conn, link.path);
            if !matches!(tree.stat(&mut conn, &path).await, Err(e) if is_behind_dfs_link(&e)) {
                return false;
            }
        }
        true
    }

    /// The item at `path` with its identity: the share's own `stat` first, so a DFS link's
    /// folder reads as the link it is; a path behind one, through it.
    async fn read_item(&self, path: &AppPath) -> Result<Item, VolumeError> {
        let smb_path = self.to_smb_path(path)?;
        let SessionLease {
            tree,
            mut conn,
            generation,
        } = self.clone_session().await?;
        let first = tree.stat_with_identity(&mut conn, &smb_path).await;
        let first = match first {
            Err(e) if tree.is_dfs && is_behind_dfs_link(&e) => {
                if self.is_a_link_folder(generation, &tree, conn, &smb_path).await {
                    return Ok(Item::DfsLink);
                }
                Err(e)
            }
            other => other,
        };
        let r = self
            .or_through_link(
                generation,
                &smb_path,
                std::future::ready(first),
                |client, tree, path| Box::pin(client.stat_with_identity(tree, path)),
            )
            .await;
        let (info, identity) = self.handle_smb_result("read_attributes", &smb_path, generation, r)?;
        Ok(Item::Entry(info, identity))
    }
}

/// How many DFS links deep [`SmbVolume::is_a_link_folder`] follows a path before calling it a
/// wall: real namespaces nest one or two; this only bounds a referral loop.
const MAX_LINK_DEPTH: usize = 8;

/// The item's whole attribute word with the four DOS attributes set to exactly `dos`, every
/// other bit as it was (smb2 masks what isn't settable on the way out).
pub(super) fn word_with_dos(current: smb2::FileAttributes, dos: DosAttributes) -> smb2::FileAttributes {
    let four = DosAttributes::ALL.windows_word();
    smb2::FileAttributes::new((current.bits() & !four) | dos.windows_word())
}

fn state_of(item: &Item) -> AttributeState {
    match item {
        Item::DfsLink => AttributeState {
            mode: None,
            flags: UserFlags::NONE,
            dos: DosAttributes::NONE,
            kind: EntryKind::Symlink,
            has_acl: false,
            system_locked: false,
            identity: None,
            owner: None,
        },
        Item::Entry(info, identity) => AttributeState {
            mode: None,
            flags: UserFlags::NONE,
            dos: DosAttributes::from_windows_word(info.attributes.bits()),
            kind: if info.is_link() {
                EntryKind::Symlink
            } else if info.is_directory {
                EntryKind::Directory
            } else {
                EntryKind::File
            },
            has_acl: false,
            system_locked: false,
            identity: identity.map(|id| FileId::from_stored(u64::from(id.volume_serial), u128::from(id.index_number))),
            owner: None,
        },
    }
}

#[cfg(test)]
#[path = "change_attributes_test.rs"]
mod tests;
