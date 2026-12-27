//! Another version in the working copy's place: the server's, or the original.

use std::io;
use std::sync::Arc;

use cmdr_operations::OriginalLook;
use cmdr_remote_edit::{ContentHash, LogEntryId, Refusal, ReloadAnswer, Ticket};
use tauri::async_runtime::spawn;

use super::super::server::{self, ServerRead};
use super::super::sessions::Msg;
use super::super::wire::RemoteEditNotOpened;
use super::{Actor, blocking};

impl Actor {
    pub(super) fn fetch(&self, reload: Ticket, instead_of: ContentHash) {
        let (server_file, tx, end) = (self.server_file(), self.tx.clone(), self.end.clone());
        let (store, id) = (self.host.store.clone(), self.id.clone());
        let known = self.session.last_known().copied();
        spawn(async move {
            let read = match (&server_file, blocking(move || store.incoming(&id)).await) {
                (Some(place), Ok(into)) => server::read(place, Some(&into), &end, Arc::new(|_, _| {})).await,
                (None, _) => Err(Some(RemoteEditNotOpened::ServerAway)),
                (_, Err(_)) => Err(Some(RemoteEditNotOpened::Unreadable)),
            };
            if let (Ok(read), Some(place)) = (&read, &server_file) {
                place.tell_panes_if_new(read.look, known);
            }
            let fetched = Msg::Fetched {
                reload,
                instead_of,
                read,
            };
            let _ = tx.send(fetched); // the session may be over
        });
    }

    pub(super) async fn bring_in_original(
        &mut self,
        entry: LogEntryId,
        instead_of: ContentHash,
    ) -> ReloadAnswer<OriginalLook> {
        let (store, originals, id) = (self.host.store.clone(), self.host.originals.clone(), self.id.clone());
        let brought = blocking(move || {
            let kept = originals
                .find(&entry)
                .ok_or_else(|| io::Error::from(io::ErrorKind::NotFound))?;
            let mut from = cmdr_fs::disk::open(kept)?;
            let mut to = cmdr_fs::private_file::create_new(&store.incoming(&id)?)?;
            io::copy(&mut from, &mut to)?;
            to.sync_all()
        })
        .await;
        match brought {
            Ok(()) => self.replace_copy(instead_of, None).await,
            Err(_) => ReloadAnswer::NotReplaced(Refusal::Other),
        }
    }

    /// What's in `incoming` takes the place of the working copy that holds `instead_of`: the server's version,
    /// or the original.
    pub(super) async fn replace_copy(
        &mut self,
        instead_of: ContentHash,
        from_server: Option<ServerRead>,
    ) -> ReloadAnswer<OriginalLook> {
        let Some(name) = self.local_name() else {
            return ReloadAnswer::NotReplaced(Refusal::Other);
        };
        let (store, id, outside) = (self.host.store.clone(), self.id.clone(), Arc::clone(&self.host.outside));
        let replaced = blocking(move || {
            outside.mark_downloaded(&store.incoming_path(&id));
            Ok(store.replace_copy(&id, &name, instead_of, &|path| outside.trash(path)))
        })
        .await;
        match (replaced, from_server) {
            (Ok(Ok(hash)), Some(read)) if hash == read.hash => ReloadAnswer::FromServer { look: read.look, hash },
            (Ok(Ok(hash)), None) => ReloadAnswer::FromOriginal { hash },
            (Ok(Err(it_stays)), _) => it_stays,
            (Ok(Ok(_)), Some(_)) | (Err(_), _) => ReloadAnswer::NotReplaced(Refusal::Other),
        }
    }
}
