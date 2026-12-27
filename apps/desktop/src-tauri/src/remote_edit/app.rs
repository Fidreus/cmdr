//! The app's own answers to what sessions need (`outside.rs`).

use std::io;
use std::path::Path;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use cmdr_fs::app_path::AppPath;
use cmdr_fs::ignore_poison::IgnorePoison;
use cmdr_fs::volume::{ResolvedVolume, Volume, VolumeId};
use cmdr_operations::Operations;
use cmdr_remote_edit::{Millis, SessionId};
use futures_util::future::{BoxFuture, FutureExt as _};
use tauri::{AppHandle, Manager as _};
use tauri_specta::Event as _;

use super::outside::{Held, News, Outside};
use super::wire::RemoteEditsChanged;
use super::{LOG_TARGET, platform, watch};
use crate::operations_host::wire::LeftoversKept;
use crate::settings::RemoteEditSettings;
use crate::volume_registry::VolumeManager;

/// `trashItemAtURL:` and its like are framework calls, which a small thread stack can overflow.
const TRASH_STACK: usize = 8 * 1024 * 1024;

pub(super) struct App {
    app: AppHandle,
    volumes: &'static VolumeManager,
    engine: Operations,
    /// The session the last notification was about, while nobody has looked at Cmdr since.
    pub(super) unseen: Arc<Mutex<Option<SessionId>>>,
}

impl App {
    pub(super) fn new(
        app: AppHandle,
        unseen: Arc<Mutex<Option<SessionId>>>,
        volumes: &'static VolumeManager,
        engine: Operations,
    ) -> Self {
        Self {
            app,
            volumes,
            engine,
            unseen,
        }
    }

    fn is_in_front(&self) -> bool {
        let main = self.app.get_webview_window("main");
        main.is_some_and(|window| window.is_focused().unwrap_or(false))
    }
}

impl Outside for App {
    fn operations(&self) -> Option<Operations> {
        Some(self.engine.clone())
    }

    fn volume(&self, id: &VolumeId) -> Option<Arc<dyn Volume>> {
        self.volumes.get(id)
    }

    fn resolve<'a>(&'a self, id: &'a VolumeId, path: &'a AppPath) -> BoxFuture<'a, ResolvedVolume> {
        self.volumes.resolve(id, path).boxed()
    }

    fn now(&self) -> Millis {
        let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH);
        Millis(now.map_or(0, |now| u64::try_from(now.as_millis()).unwrap_or(u64::MAX)))
    }

    fn after(&self, time: Duration) -> BoxFuture<'static, ()> {
        tokio::time::sleep(time).boxed()
    }

    fn settings(&self) -> RemoteEditSettings {
        crate::settings::load_remote_edit_settings(&self.app)
    }

    fn watch(&self, folder: &Path, on_touch: Box<dyn Fn() + Send + Sync>) -> Option<Held> {
        watch::folder(folder, on_touch)
    }

    fn trash(&self, path: &Path) -> io::Result<()> {
        let path = path.to_path_buf();
        let trashing = std::thread::Builder::new()
            .name("remote-edit-trash".to_string())
            .stack_size(TRASH_STACK)
            .spawn(move || cmdr_operations::move_to_trash_sync(&path).map(|_in_trash| ()))?;
        match trashing.join() {
            Ok(Ok(())) => Ok(()),
            Ok(Err(e)) => {
                log::warn!(target: LOG_TARGET, "the Trash didn't take a working copy: {}", cmdr_fs::log_error::LogError(&e));
                Err(io::Error::from(io::ErrorKind::Other))
            }
            Err(_) => Err(io::Error::from(io::ErrorKind::Other)),
        }
    }

    fn mark_downloaded(&self, file: &Path) {
        if let Err(e) = platform::mark_downloaded(file) {
            log::warn!(target: LOG_TARGET, "a working copy goes without the mark for downloads: {:?}", e.kind());
        }
    }

    fn stay_awake(&self) -> Option<Held> {
        Some(Box::new(platform::stay_awake()))
    }

    fn tell(&self, news: News) {
        let told = match news {
            News::Changed(edits) => RemoteEditsChanged(edits).emit(&self.app),
            News::OpenEnded(ended) => ended.emit(&self.app),
            News::LastSaveUnsure(notice) => LeftoversKept(notice).emit(&self.app),
            News::Notice(id, notice) => {
                if !self.is_in_front() {
                    *self.unseen.lock_ignore_poison() = Some(id);
                }
                notice.emit(&self.app)
            }
        };
        if let Err(e) = told {
            log::warn!(target: LOG_TARGET, "couldn't tell the windows about an edited file: {e}");
        }
    }
}
