//! What editing sessions need of everything around them, behind one trait so the tests bring a server,
//! a clock, an editor, and a Trash of their own. The app's answers: `app.rs`.

use std::any::Any;
use std::io;
use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use cmdr_fs::app_path::AppPath;
use cmdr_fs::volume::{ResolvedVolume, Volume, VolumeId};
use cmdr_operations::{LeftoversKeptEvent, Operations};
use cmdr_remote_edit::{Millis, SessionId};
use futures_util::future::BoxFuture;

use super::wire::{RemoteEditNotice, RemoteEditOpenEnded, RemoteEdits};
use crate::settings::RemoteEditSettings;

/// Something held until it's dropped: a folder watch, or the promise not to nap.
pub(crate) type Held = Box<dyn Any + Send>;

/// What the main window hears.
#[derive(Debug, Clone)]
pub(crate) enum News {
    Changed(RemoteEdits),
    OpenEnded(RemoteEditOpenEnded),
    Notice(SessionId, RemoteEditNotice),
    /// The last save of an edit that's ending landed, and nobody can tell whether the file kept who can
    /// open it. Its row, which says so otherwise, is about to go.
    LastSaveUnsure(LeftoversKeptEvent),
}

pub(crate) trait Outside: Send + Sync + 'static {
    /// The write engine. `None` before it's there.
    fn operations(&self) -> Option<Operations>;
    /// The volume behind `id` now, `None` while nothing serves it.
    fn volume(&self, id: &VolumeId) -> Option<Arc<dyn Volume>>;
    /// What serves `path` on `id`: a zip's own volume, for a file inside one.
    fn resolve<'a>(&'a self, id: &'a VolumeId, path: &'a AppPath) -> BoxFuture<'a, ResolvedVolume>;
    fn now(&self) -> Millis;
    fn after(&self, time: Duration) -> BoxFuture<'static, ()>;
    fn settings(&self) -> RemoteEditSettings;
    /// Watches what happens right inside `folder`. `None` when the OS won't: then a save would go unseen,
    /// so no app gets the file. `on_touch` runs on the watcher's thread.
    fn watch(&self, folder: &Path, on_touch: Box<dyn Fn() + Send + Sync>) -> Option<Held>;
    /// Moves a file to the Trash. Blocks.
    fn trash(&self, path: &Path) -> io::Result<()>;
    /// Gives `file` the OS's mark for downloaded files. Blocks.
    fn mark_downloaded(&self, file: &Path);
    /// Keeps the OS from slowing Cmdr down in the background, until dropped.
    fn stay_awake(&self) -> Option<Held>;
    fn tell(&self, news: News);
}
