//! Each store's part of an import, as a [`Step`] over the live store: its own lock, its own write, so
//! nothing a running Cmdr saves meanwhile gets lost, and an undo that takes out what went in.
//!
//! ❗ A list's own save never answers with a failure: it keeps the change for the session and raises
//! the "didn't save" notice (`cmdr_state_recovery::unsaved`). So a step asks [`landed`] after its
//! writes, and the undo's save, back at what's on disk, closes the notice again.

use std::collections::BTreeMap;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use cmdr_fs::volume::VolumeId;
use cmdr_network::manual_servers::{self, HostEdit};
use cmdr_network::{
    known_shares, nfs_known_places, nfs_volume_wiring, s3_known_places, sftp_known_servers, webdav_known_servers,
};
use cmdr_presets::MAX_PRESETS;
use serde_json::Value;
use tauri::{AppHandle, Runtime};
use tauri_plugin_store::Store;

use super::content::Theme;
use super::servers::Servers;
use super::transaction::{Step, StepFailed};
use crate::favorites::store::{self as favorites, Favorite};
use crate::state_recovery::unsaved::{SaveRetry, SavedList, retry, unsaved_lists};

/// Whether everything in `lists` is on disk, after one more try at what isn't.
fn landed(lists: &[SavedList]) -> Result<(), StepFailed> {
    let mut outcome = Ok(());
    for unsaved in unsaved_lists() {
        if lists.contains(&unsaved.list) && matches!(retry(unsaved.list), SaveRetry::Unsaved { .. }) {
            outcome = Err(StepFailed);
        }
    }
    outcome
}

// ---------------------------------------------------------------------------
// settings.json and shortcuts.json
// ---------------------------------------------------------------------------

/// Keys of one of the frontend's stores. Every window shares the plugin's one copy in memory, and a
/// window saves only keys it changed itself, so what lands here isn't written over.
pub struct PluginStoreKeys<R: Runtime> {
    store: Arc<Store<R>>,
    changes: Vec<(String, Value)>,
    before: Vec<(String, Option<Value>)>,
    /// The memory holds something this step put there, or took back, that the file doesn't have yet.
    unsaved: bool,
}

impl<R: Runtime> PluginStoreKeys<R> {
    pub fn new(store: Arc<Store<R>>, changes: Vec<(String, Value)>) -> Self {
        Self {
            store,
            changes,
            before: Vec::new(),
            unsaved: false,
        }
    }

    fn save(&mut self) -> Result<(), StepFailed> {
        let saved = self.store.save();
        self.unsaved = saved.is_err();
        saved.map_err(|e| {
            log::warn!(target: "settings_file", "a settings store didn't save: {e}");
            StepFailed
        })
    }
}

impl<R: Runtime> Step for PluginStoreKeys<R> {
    fn apply(&mut self) -> Result<(), StepFailed> {
        if self.changes.is_empty() {
            return Ok(());
        }
        for (key, value) in &self.changes {
            self.before.push((key.clone(), self.store.get(key)));
            self.store.set(key.clone(), value.clone());
        }
        self.save()
    }

    fn undo(&mut self) -> Result<(), StepFailed> {
        if self.before.is_empty() && !self.unsaved {
            return Ok(());
        }
        for (key, value) in self.before.drain(..).rev() {
            match value {
                Some(value) => self.store.set(key, value),
                None => {
                    self.store.delete(key);
                }
            }
        }
        self.save()
    }
}

// ---------------------------------------------------------------------------
// Favorites
// ---------------------------------------------------------------------------

pub struct Favorites {
    pub add: Vec<Favorite>,
    pub letters: BTreeMap<VolumeId, String>,
    pub added: favorites::Imported,
}

impl Step for Favorites {
    fn apply(&mut self) -> Result<(), StepFailed> {
        self.added = favorites::import(&self.add, &self.letters);
        landed(&[SavedList::Favorites])
    }

    fn undo(&mut self) -> Result<(), StepFailed> {
        favorites::take_back_import(&std::mem::take(&mut self.added));
        landed(&[SavedList::Favorites])
    }
}

// ---------------------------------------------------------------------------
// Saved servers
// ---------------------------------------------------------------------------

const SERVER_LISTS: [SavedList; 6] = [
    SavedList::SftpServers,
    SavedList::WebdavServers,
    SavedList::S3Places,
    SavedList::NfsPlaces,
    SavedList::SmbServers,
    SavedList::SmbShares,
];

/// The servers that aren't saved yet. ❗ A save without contact, whatever the protocol: nothing is
/// dialed until the person opens one.
pub struct SavedServers {
    pub add: Servers,
    /// The app's data folder, where the SMB servers' own file is.
    pub data_dir: Option<PathBuf>,
    /// How to take back each server that went in, in order.
    pub undo: Vec<TakeBack>,
}

pub enum TakeBack {
    Sftp(sftp_known_servers::KnownSftpServer),
    Webdav {
        url: String,
        username: String,
    },
    S3(VolumeId),
    Nfs(VolumeId),
    SmbHost(String),
    SmbShare(Box<known_shares::KnownNetworkShare>),
    /// The share's fast connection was switched off.
    DirectOff {
        server: String,
        share: String,
    },
}

/// Whether `share` is saved already, under the server's name or its place.
pub fn is_share_saved(share: &known_shares::KnownNetworkShare) -> bool {
    known_shares::get_known_share(&share.server_name, &share.share_name).is_some()
        || known_shares::share_by_volume_id(&known_shares::place_id(share)).is_some()
}

impl SavedServers {
    fn add_all(&mut self) -> Result<(), StepFailed> {
        let network = crate::network_host::network();
        for server in &self.add.sftp {
            if sftp_known_servers::find(&server.host, server.port, &server.username).is_none() {
                sftp_known_servers::remember(server.clone());
                self.undo.push(TakeBack::Sftp(server.clone()));
            }
        }
        for server in &self.add.webdav {
            if webdav_known_servers::find(&server.url, &server.username).is_none() {
                webdav_known_servers::remember(server.clone());
                self.undo.push(TakeBack::Webdav {
                    url: server.url.clone(),
                    username: server.username.clone(),
                });
            }
        }
        for named in &self.add.s3 {
            let Some(id) = named.place.volume_id() else {
                return Err(StepFailed);
            };
            if s3_known_places::find(&id).is_some() {
                continue;
            }
            // An account that's here keeps the name it has here.
            let account = named.place.account_id();
            let is_new = !s3_known_places::all()
                .iter()
                .any(|place| place.account_id().is_some() && place.account_id() == account);
            s3_known_places::remember(named.place.clone());
            self.undo.push(TakeBack::S3(id));
            if let Some(account) = account.filter(|_| is_new && !named.name.is_empty()) {
                s3_known_places::rename_account(account.as_str(), &named.name);
            }
        }
        for named in &self.add.nfs {
            let id = named.place.volume_id();
            if nfs_known_places::find(&id).is_some() {
                continue;
            }
            let is_new = !nfs_known_places::all()
                .iter()
                .any(|place| place.host.eq_ignore_ascii_case(&named.place.host) && place.port == named.place.port);
            let name = if is_new { named.name.as_str() } else { "" };
            // Not connected, since it isn't saved, so this writes the store and contacts nothing.
            tauri::async_runtime::block_on(nfs_volume_wiring::save_without_connecting(
                network,
                named.place.clone(),
                name,
            ));
            self.undo.push(TakeBack::Nfs(id));
        }
        for host in &self.add.smb_hosts {
            let id = host.id();
            let saved = manual_servers::all(self.data_dir.as_deref());
            if saved.iter().any(|entry| entry.id == id) {
                continue;
            }
            let details = HostEdit {
                name: host.name.clone(),
                username: host.username.clone(),
            };
            let news = &*network.live.news;
            manual_servers::save_manual_server_without_contact(&host.typed(), &details, self.data_dir.as_deref(), news)
                .map_err(|_| StepFailed)?;
            self.undo.push(TakeBack::SmbHost(id));
        }
        for share in &self.add.smb_shares {
            let row = &share.row;
            if is_share_saved(row) {
                continue;
            }
            known_shares::remember_share(row.clone());
            self.undo.push(TakeBack::SmbShare(Box::new(row.clone())));
            if !share.direct_connection && known_shares::direct_connection_enabled(&[&row.server_name], &row.share_name)
            {
                known_shares::set_direct_connection_enabled(&row.server_name, &row.share_name, false);
                self.undo.push(TakeBack::DirectOff {
                    server: row.server_name.clone(),
                    share: row.share_name.clone(),
                });
            }
        }
        Ok(())
    }
}

impl Step for SavedServers {
    fn apply(&mut self) -> Result<(), StepFailed> {
        self.add_all()?;
        landed(&SERVER_LISTS)
    }

    fn undo(&mut self) -> Result<(), StepFailed> {
        // Each gets its turn: one that's gone already mustn't leave the rest in.
        for taken in self.undo.drain(..).rev() {
            match taken {
                TakeBack::Sftp(server) => {
                    sftp_known_servers::forget(&server.host, server.port, &server.username);
                }
                TakeBack::Webdav { url, username } => {
                    webdav_known_servers::forget(&url, &username);
                }
                TakeBack::S3(id) => {
                    s3_known_places::forget(&id);
                }
                TakeBack::Nfs(id) => {
                    nfs_known_places::forget(&id);
                }
                TakeBack::SmbHost(id) => {
                    let events = &*crate::network_host::network().events;
                    // It only refuses one that isn't there. A write that didn't land is `landed`'s to say.
                    let _ = manual_servers::remove_manual_server(&id, self.data_dir.as_deref(), events);
                }
                TakeBack::SmbShare(row) => {
                    known_shares::forget_rows(&[*row]);
                }
                TakeBack::DirectOff { server, share } => {
                    known_shares::set_direct_connection_enabled(&server, &share, true);
                }
            }
        }
        landed(&SERVER_LISTS)
    }
}

// ---------------------------------------------------------------------------
// Presets
// ---------------------------------------------------------------------------

/// Presets that aren't here by name, put at the end of their list. `list` reads and changes the live
/// one; `saved` is the file behind it.
pub struct Presets<P, E> {
    pub add: Vec<P>,
    pub list: E,
    pub saved: SavedList,
    /// The keys (names) that went in.
    pub added: Vec<String>,
}

impl<P, E> Step for Presets<P, E>
where
    P: cmdr_presets::Preset + Clone,
    E: FnMut(&mut dyn FnMut(&mut Vec<P>) -> bool),
{
    fn apply(&mut self) -> Result<(), StepFailed> {
        let mut all_fit = true;
        let (add, added) = (&self.add, &mut self.added);
        (self.list)(&mut |list| {
            for preset in add {
                let key = preset.key();
                if list.iter().any(|here| here.key() == key) {
                    continue;
                }
                if cmdr_presets::save_in(list, preset.clone(), MAX_PRESETS).is_err() {
                    all_fit = false;
                    break;
                }
                added.push(key);
            }
            !added.is_empty()
        });
        if all_fit {
            landed(&[self.saved])
        } else {
            Err(StepFailed)
        }
    }

    fn undo(&mut self) -> Result<(), StepFailed> {
        let added = std::mem::take(&mut self.added);
        if !added.is_empty() {
            (self.list)(&mut |list| {
                list.retain(|preset| !added.contains(&preset.key()));
                true
            });
        }
        landed(&[self.saved])
    }
}

// ---------------------------------------------------------------------------
// Themes
// ---------------------------------------------------------------------------

/// Theme files the folder has none of by that name.
pub struct Themes {
    pub folder: PathBuf,
    pub add: Vec<Theme>,
    pub written: Vec<PathBuf>,
}

impl Themes {
    fn write(&mut self, theme: &Theme) -> std::io::Result<()> {
        let path = self.folder.join(&theme.file);
        // Never over a file that turned up since: it's the person's.
        let mut file = std::fs::OpenOptions::new().write(true).create_new(true).open(&path)?;
        self.written.push(path);
        file.write_all(theme.text.as_bytes())?;
        file.sync_all()
    }
}

impl Step for Themes {
    fn apply(&mut self) -> Result<(), StepFailed> {
        if self.add.is_empty() {
            return Ok(());
        }
        let written = std::fs::create_dir_all(&self.folder).and_then(|()| {
            std::mem::take(&mut self.add)
                .iter()
                .try_for_each(|theme| self.write(theme))
        });
        written.map_err(|e| {
            log::warn!(target: "settings_file", "a theme file wasn't written: {:?}", e.kind());
            StepFailed
        })
    }

    fn undo(&mut self) -> Result<(), StepFailed> {
        // One that won't go stays listed, for the next try.
        self.written
            .retain(|path| std::fs::remove_file(path).is_err() && path.symlink_metadata().is_ok());
        if self.written.is_empty() {
            Ok(())
        } else {
            Err(StepFailed)
        }
    }
}

/// Whether the themes folder has a file `name` names, in any case.
pub fn has_theme(folder: &Path, name: &str) -> bool {
    use crate::themes::folder::{NotLocated, locate};
    !matches!(
        locate(folder, name),
        Err(NotLocated::FolderMissing | NotLocated::Missing)
    )
}

/// The store the frontend loaded from `path`, or `None` when no window has yet.
pub fn plugin_store<R: Runtime>(app: &AppHandle<R>, file: &str) -> Option<Arc<Store<R>>> {
    use tauri_plugin_store::StoreExt as _;
    let path = tauri_plugin_store::resolve_store_path(app, crate::config::plugin_store_path(file)).ok()?;
    app.get_store(path)
}

#[cfg(test)]
#[path = "steps_tests.rs"]
mod tests;
