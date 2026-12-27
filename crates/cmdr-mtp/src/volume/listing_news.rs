//! Telling the open listings what Cmdr itself changed on a phone: the body behind
//! `MtpVolume`'s `Volume::notify_mutation`. What the phone reports by itself goes through
//! `connection/event_loop.rs`.

use super::MtpVolume;
use crate::connection::twins;
use cmdr_fs::app_path::{AppName, AppPath, ListedFolder};
use cmdr_fs::log_error::LogError;
use cmdr_fs::log_private::LogPrivate;
use cmdr_fs::volume::{DirectoryChange, MutationEvent, Volume};
use log::debug;

impl MtpVolume {
    /// Patches the row `mutation` is about in `parent_path`'s listing, by a fresh look at it.
    pub(super) async fn tell_listings(&self, parent_path: &AppPath, mutation: MutationEvent) {
        let listings = self.manager.host().listings();
        // A change "in" a twin's row path minus its name is a change to a
        // twin: the by-name patches below can't tell it from its sibling, so
        // the folder is re-read instead.
        if let Some(folder) = twins::picked_folder(parent_path) {
            if let Some(folder_url) = self.to_url_path(folder) {
                listings.directory_changed(&self.volume_id, &folder_url, DirectoryChange::FullRefresh);
            }
            return;
        }
        // Normalize once so every branch (incl. get_metadata's parent
        // lookup) sees the canonical absolute MTP URL. Callers happily
        // hand us either form depending on which layer they came from.
        let Some(parent_url) = self.to_url_path(parent_path) else {
            return;
        };
        let parent_ref = &parent_url;
        // A child joins as the folder joins (`ListedFolder`): typed under a canonical
        // one, so a name holding `\` stays one name on Windows. Every name here is LISTED
        // row text (`MutationEvent`'s spelling), so it crosses the listed-name door into
        // the app path the stat decodes back to the device's name (#1355).
        let in_parent = |name: &str| {
            AppName::from_listed_text(name)
                .ok()
                .and_then(|name| ListedFolder::new(&parent_url).join(&name).ok())
        };
        // MTP's get_metadata lists the parent dir to find the entry, which is expensive
        // but correct. The MTP event loop (connection/event_loop.rs) also handles
        // change notifications, so this is belt-and-suspenders for self-mutations.
        match mutation {
            MutationEvent::Created(ref name) | MutationEvent::Modified(ref name) => {
                let Some(entry_path) = in_parent(name) else { return };
                match self.get_metadata(&entry_path).await {
                    Ok(entry) => {
                        let change = if matches!(mutation, MutationEvent::Created(_)) {
                            DirectoryChange::Added(entry)
                        } else {
                            DirectoryChange::Modified(entry)
                        };
                        listings.directory_changed(&self.volume_id, parent_ref, change);
                    }
                    Err(e) => {
                        debug!(
                            "MtpVolume::notify_mutation: couldn't stat {}: {}",
                            LogPrivate::path(&entry_path),
                            LogError(&e)
                        );
                    }
                }
            }
            MutationEvent::Deleted(name) => {
                listings.directory_changed(&self.volume_id, parent_ref, DirectoryChange::Removed(name));
            }
            MutationEvent::Renamed { from, to } => {
                let Some(new_path) = in_parent(&to) else { return };
                match self.get_metadata(&new_path).await {
                    Ok(entry) => {
                        listings.directory_changed(
                            &self.volume_id,
                            parent_ref,
                            DirectoryChange::Renamed {
                                old_name: from,
                                new_entry: entry,
                            },
                        );
                    }
                    Err(e) => {
                        debug!(
                            "MtpVolume::notify_mutation: couldn't stat renamed entry {}: {}",
                            LogPrivate::path(&new_path),
                            LogError(&e)
                        );
                    }
                }
            }
        }
    }
}
