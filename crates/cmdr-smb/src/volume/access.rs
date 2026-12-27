//! `Volume::write_giving_access`: a staged file that gets another file's access list before its
//! first byte, so an edited private file never lies on the share for more people to read.
//!
//! The list goes on beside the open writer, which keeps the access it opened with: a list that
//! forbids this account to write doesn't stop the upload. ❗ So this always streams, ❌ never the
//! one-frame write, whose bytes land with the CREATE.
//!
//! `Volume::renew_access` asks the same once more right before the swap, for a list somebody changed
//! during the upload.
//!
//! What a difference means: `access_list.rs`. `DETAILS.md` § "Who may open a saved file".

use std::future::Future;
use std::ops::ControlFlow;
use std::pin::Pin;

use cmdr_fs::app_path::AppPath;
use cmdr_fs::log_private::LogPrivate;
use cmdr_fs::volume::{
    GivenAccess, NotPublished, StreamLength, StreamWriteProgress, VolumeError, VolumeReadStream, WriteMode,
};
use log::{Level, debug};
use smb2::client::{Connection, Tree};
use smb2::types::status::NtStatus;
use smb2::{Dacl, SecurityDescriptor};

use super::SmbVolume;
use super::access_list::{Verdict, changed_hands, weigh};
use super::checkpointed_write::Streamed;
use super::dfs_links::{LinkClient, is_behind_dfs_link, target_of};
use super::link_sense::open_to_delete;
use super::session::{LeaseOn, TransferLease};
use super::state::{RanOn, ends_the_session};
use super::write_carries::WriteCarries;

/// The session [`SmbVolume::give_access`] works on, beside the writer.
struct Beside<'a> {
    tree: &'a Tree,
    conn: &'a Connection,
    ran_on: RanOn,
    on: &'a LeaseOn,
}

/// When a staged file is given its access.
#[derive(Clone, Copy)]
enum Moment {
    /// It's empty, and has whatever its folder gives a new file.
    BeforeTheBytes,
    /// It's written, with the access the other file had when that began.
    BeforeTheSwap,
}

/// What a server said when asked for a file's descriptor.
enum Asked {
    Is(SecurityDescriptor),
    /// It keeps none, for any file.
    HasNone,
    /// Not to this account, or not in a form anybody understands.
    WontSay,
}

impl SmbVolume {
    /// Inherent body for the `write_giving_access` trait method.
    pub(super) fn write_giving_access_impl<'a>(
        &'a self,
        temp: &'a AppPath,
        mode: WriteMode,
        access_of: &'a AppPath,
        length: StreamLength,
        stream: Box<dyn VolumeReadStream>,
        on_progress: &'a (dyn Fn(StreamWriteProgress) -> ControlFlow<()> + Sync),
    ) -> Pin<Box<dyn Future<Output = Result<GivenAccess, NotPublished>> + Send + 'a>> {
        let written = self.guarded(self.write_with_access(temp, mode, access_of, length, stream, on_progress));
        Box::pin(async move { written.await?.ok_or(NotPublished::AccessWouldChange) })
    }

    /// Inherent body for the `renew_access` trait method.
    pub(super) fn renew_access_impl<'a>(
        &'a self,
        temp: &'a AppPath,
        access_of: &'a AppPath,
    ) -> Pin<Box<dyn Future<Output = Result<GivenAccess, NotPublished>> + Send + 'a>> {
        let renewed = self.guarded(async move {
            let (smb_path, other) = (self.to_smb_path(temp)?, self.to_smb_path(access_of)?);
            let TransferLease { tree, conn, ran_on, on } = self.transfer_lease().await?;
            let beside = Beside {
                tree: &tree,
                conn: &conn,
                ran_on,
                on: &on,
            };
            self.give_access(&beside, &other, &smb_path, Moment::BeforeTheSwap)
                .await
        });
        Box::pin(async move { renewed.await?.ok_or(NotPublished::AccessWouldChange) })
    }

    /// `None`: the file would be open to more people, so nothing was uploaded and it's gone again.
    async fn write_with_access(
        &self,
        temp: &AppPath,
        mode: WriteMode,
        access_of: &AppPath,
        length: StreamLength,
        mut stream: Box<dyn VolumeReadStream>,
        on_progress: &(dyn Fn(StreamWriteProgress) -> ControlFlow<()> + Sync),
    ) -> Result<Option<GivenAccess>, VolumeError> {
        let (smb_path, other) = (self.to_smb_path(temp)?, self.to_smb_path(access_of)?);
        let TransferLease { tree, conn, ran_on, on } = self.transfer_lease().await?;
        let carried = self.carried_for_write(&*stream);
        let delete_partial = self.partial_deleter(&smb_path);
        self.inner.write_checkpoints.forget(&smb_path);

        // The writer owns `conn`.
        let mut side_conn = conn.clone();
        let opened = Box::pin(self.open_writer(&tree, conn, (ran_on, &on), &smb_path, mode)).await;
        let writer = self.handle_smb_result("write_giving_access(open)", &smb_path, ran_on, opened)?;
        self.changed_on_share(&smb_path);
        let beside = Beside {
            tree: &tree,
            conn: &side_conn,
            ran_on,
            on: &on,
        };
        let given = match Box::pin(self.give_access(&beside, &other, &smb_path, Moment::BeforeTheBytes)).await {
            // The last moment nothing has gone out yet.
            Ok(Some(_)) if on_progress(StreamWriteProgress::new(0, length)).is_break() => {
                Err(VolumeError::Cancelled("Operation cancelled by user".into()))
            }
            given => given,
        };
        let given = match given {
            Ok(Some(given)) => given,
            stopped => {
                let _ = writer.abort().await;
                delete_partial().await;
                return stopped;
            }
        };

        let streamed = Streamed {
            smb_path: &smb_path,
            ran_on,
            length,
            on_progress,
            // An edited file's upload starts over after an outage.
            continuable: false,
            created: None,
        };
        let carries = WriteCarries {
            tree: &tree,
            side_conn: &mut side_conn,
            carried: &carried,
        };
        let closed =
            Box::pin(self.stream_into_writer(writer, &streamed, &mut *stream, carries, &delete_partial)).await?;
        Box::pin(self.written(temp, closed, &carried, stream.modified_at())).await;
        Ok(Some(given))
    }

    /// Gives the file at `new` the access list of the one at `other`, and answers what it
    /// came to. `None` when more people may open it all the same, or when nobody could take it away
    /// again under that list. One round trip where a new file has that access by itself, else four.
    async fn give_access(
        &self,
        beside: &Beside<'_>,
        other: &str,
        new: &str,
        at: Moment,
    ) -> Result<Option<GivenAccess>, VolumeError> {
        let (was, first) = tokio::join!(self.access_at(beside, other), self.access_at(beside, new));
        let (was, first) = (was?, first?.told());
        let given = |unsure, now: Option<&SecurityDescriptor>, was| {
            Ok(Some(GivenAccess {
                unsure,
                changed_hands: now.is_some_and(|now| changed_hands(was, now)),
            }))
        };
        let was = match was {
            Asked::Is(was) => was,
            Asked::HasNone | Asked::WontSay => {
                return Ok(Some(GivenAccess {
                    unsure: matches!(was, Asked::WontSay),
                    changed_hands: false,
                }));
            }
        };
        // A share that keeps no lists answers none for any file.
        let Some(dacl) = was.dacl() else {
            return given(false, first.as_ref(), &was);
        };
        let has_it = first.as_ref().is_some_and(|first| match at {
            Moment::BeforeTheBytes => first.grants_same_access_as(&was),
            // It got the list already, and this is what the server made of it.
            Moment::BeforeTheSwap => weigh(&was, first) == Verdict::Same,
        });
        let mut now = first.clone();
        if !has_it && self.set_access(beside, new, dacl).await? {
            // ❗ "Done" proves nothing: a server may keep something else, or nothing at all.
            let (read, can_go) = tokio::join!(self.access_at(beside, new), self.can_be_deleted(beside, new));
            now = read?.told();
            if !can_go? {
                debug!(
                    "SmbVolume::write_giving_access(share={:?}): nobody could delete {:?} under that list",
                    LogPrivate::volume(&self.inner.share_name),
                    LogPrivate::file_path(new),
                );
                // Whoever stops here deletes it, which its first list allows.
                if let Some(first) = first.as_ref().and_then(SecurityDescriptor::dacl) {
                    self.set_access(beside, new, first).await?;
                }
                return Ok(None);
            }
        }
        let Some(now) = now else {
            return given(true, None, &was);
        };
        let verdict = weigh(&was, &now);
        if verdict != Verdict::Same {
            debug!(
                "SmbVolume::write_giving_access(share={:?}): {verdict:?}: {:?} got {:?}, wanted {:?}",
                LogPrivate::volume(&self.inner.share_name),
                LogPrivate::file_path(new),
                now,
                was
            );
        }
        match verdict {
            Verdict::OpensUp => Ok(None),
            Verdict::Same | Verdict::CantTell => given(verdict == Verdict::CantTell, Some(&now), &was),
        }
    }

    async fn access_at(&self, beside: &Beside<'_>, smb_path: &str) -> Result<Asked, VolumeError> {
        let ask = |tree: Tree, mut conn: Connection, path: String| async move {
            tree.get_security_descriptor(&mut conn, &path).await
        };
        match self.on_the_file(beside, smb_path, ask).await? {
            Ok(descriptor) => Ok(Asked::Is(descriptor)),
            Err(e) if e.kind() == smb2::ErrorKind::Unsupported && e.status().is_some() => Ok(Asked::HasNone),
            Err(e) => self
                .refusal("write_giving_access(read)", smb_path, beside.ran_on, e)
                .map(|()| Asked::WontSay),
        }
    }

    /// Whether the server says it took `dacl`.
    async fn set_access(&self, beside: &Beside<'_>, smb_path: &str, dacl: &Dacl) -> Result<bool, VolumeError> {
        let set =
            |tree: Tree, mut conn: Connection, path: String| async move { tree.set_dacl(&mut conn, &path, dacl).await };
        match self.on_the_file(beside, smb_path, set).await? {
            Ok(()) => Ok(true),
            Err(e) => self
                .refusal("write_giving_access(set)", smb_path, beside.ran_on, e)
                .map(|()| false),
        }
    }

    /// Whether this account may delete the file, by its own list or its folder's. An open for it
    /// that changes nothing asks, so the server weighs both.
    async fn can_be_deleted(&self, beside: &Beside<'_>, smb_path: &str) -> Result<bool, VolumeError> {
        let ask = |tree: Tree, conn: Connection, path: String| async move { open_to_delete(&tree, &conn, &path).await };
        let Err(e) = self.on_the_file(beside, smb_path, ask).await? else {
            return Ok(true);
        };
        let is_denied = e.status() == Some(NtStatus::ACCESS_DENIED);
        // ❗ Beside the open writer, which shares the file with nobody, a yes is a sharing violation:
        // a server asks who's asking first. Any other answer says nothing against it.
        self.refusal("write_giving_access(delete)", smb_path, beside.ran_on, e)
            .map(|()| !is_denied)
    }

    /// `ask`s about the file at `smb_path`, wherever a DFS link leads.
    async fn on_the_file<T, F: Future<Output = Result<T, smb2::Error>>>(
        &self,
        beside: &Beside<'_>,
        smb_path: &str,
        ask: impl Fn(Tree, Connection, String) -> F,
    ) -> Result<Result<T, smb2::Error>, VolumeError> {
        if !self.inner.link_paths.covers(smb_path) {
            let answer = ask(beside.tree.clone(), beside.conn.clone(), smb_path.to_owned()).await;
            if !matches!(&answer, Err(e) if is_behind_dfs_link(e)) {
                return Ok(answer);
            }
        }
        let mut client = self.link_client(beside).await?;
        let client = client.client();
        let there = target_of(client, beside.tree, smb_path).await;
        Ok(
            match there.and_then(|(tree, path)| Ok((client.connection_for(&tree)?, tree, path))) {
                Ok((conn, tree, path)) => ask(tree, conn, path).await,
                Err(e) => Err(e),
            },
        )
    }

    /// The client to follow a link with. A session replaced under the writer is a lost one.
    async fn link_client(&self, beside: &Beside<'_>) -> Result<LinkClient<'_>, VolumeError> {
        let client = self.inner.link_client(beside.ran_on, beside.on).await;
        client.ok_or_else(|| VolumeError::DeviceDisconnected("the session was replaced".into()))
    }

    /// `Ok` for the server's no, which is an answer. ❗ `Err` for anything else, through the funnel:
    /// a connection that broke or went silent says nothing about the file.
    fn refusal(&self, op: &str, smb_path: &str, ran_on: RanOn, error: smb2::Error) -> Result<(), VolumeError> {
        let is_an_answer =
            (error.status().is_some() || error.kind() == smb2::ErrorKind::InvalidData) && !ends_the_session(&error);
        match self.handle_smb_result_logging_at(Level::Debug, op, smb_path, ran_on, Err(error)) {
            Err(mapped) if is_an_answer && mapped.transport_fault().is_none() => Ok(()),
            answered => answered,
        }
    }
}

impl Asked {
    fn told(self) -> Option<SecurityDescriptor> {
        match self {
            Self::Is(descriptor) => Some(descriptor),
            Self::HasNone | Self::WontSay => None,
        }
    }
}
