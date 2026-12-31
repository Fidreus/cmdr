//! The links in the folders a MOVE takes: a move follows a link, but for one to a folder that its
//! server lists as only a link, which moves as the link or stays (`../DETAILS.md` § "Symlinks are
//! opaque to a move").

use std::sync::Arc;

use cmdr_fs::app_path::AppPath;
use cmdr_fs::volume::{Volume, VolumeError};

use super::super::super::super::state::WriteOperationState;
use super::{HoldsLinks, LinkCarry, ListedLink};

impl LinkCarry {
    /// What a move into `dest_root` does with the links in the folders it takes. A selected link is
    /// followed, so none is among them. `None` where the walk has a rule of its own: a link in an
    /// archive waits for the end, and one in an agent's move stays.
    pub(in super::super) fn for_move(
        state: &WriteOperationState,
        source_volume: &Arc<dyn Volume>,
        dest_volume: &Arc<dyn Volume>,
        dest_root: &AppPath,
    ) -> Option<Self> {
        let has_its_own_rule = source_volume.links_land_last() || state.is_an_agents();
        (!has_its_own_rule).then(|| Self {
            possible: dest_volume.can_hold_links(),
            dest_root: Some(dest_root.to_owned()),
            moves: true,
            ..Self::default()
        })
    }

    /// What this copy or move does with a link its walk met in a folder. `is_directory` is what the
    /// listing made of it.
    pub(in super::super) async fn met_in_a_folder(
        &self,
        state: &Arc<WriteOperationState>,
        source_volume: &Arc<dyn Volume>,
        dest_volume: &Arc<dyn Volume>,
        link: &AppPath,
        is_directory: bool,
    ) -> Result<ListedLink, VolumeError> {
        match (self.moves, is_directory) {
            (false, _) => self.listed(state, source_volume, dest_volume, link).await,
            (true, true) => Ok(ListedLink::Followed),
            (true, false) => self.listed_as_no_folder(state, source_volume, dest_volume, link).await,
        }
    }

    /// What a move does with a link that its server lists as no folder (SFTP, NFS). One to a file is
    /// followed, as ever. One to a folder, or to where the server won't go, has no stream to read: it
    /// moves as the link, or it stays.
    async fn listed_as_no_folder(
        &self,
        state: &Arc<WriteOperationState>,
        source_volume: &Arc<dyn Volume>,
        dest_volume: &Arc<dyn Volume>,
        link: &AppPath,
    ) -> Result<ListedLink, VolumeError> {
        let has_no_stream = match source_volume.get_metadata(link).await {
            Ok(reached) if reached.is_directory => true,
            // The link itself: what it leads to is gone, or the server won't follow it there.
            Ok(reached) if reached.is_symlink => {
                let opened = source_volume.open_read_stream(link).await;
                matches!(opened, Err(VolumeError::NotSupported))
            }
            Err(e) if e.transport_fault().is_some() => return Err(e),
            // Opening it says what's wrong with it, as ever.
            Ok(_) | Err(_) => false,
        };
        if !has_no_stream {
            return Ok(ListedLink::Followed);
        }
        if !self.possible {
            return Ok(ListedLink::LeftOut);
        }
        let target = match source_volume.read_link_target(link).await {
            Ok(Some(target)) => target,
            Ok(None) | Err(VolumeError::NotSupported) => return Ok(ListedLink::LeftOut),
            Err(e) => return Err(e),
        };
        Ok(match self.destination_holds_links(state, dest_volume).await {
            HoldsLinks::No => ListedLink::LeftOut,
            // Where the proof was refused for another reason, making this one says which.
            HoldsLinks::Yes | HoldsLinks::CantTell => ListedLink::Lands(target),
        })
    }
}
