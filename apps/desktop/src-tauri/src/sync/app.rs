//! The app's one session store ([`app_sync`]), on Tauri's runtime, and the emitter
//! that turns a session's reports into Tauri events.

use std::sync::{Arc, LazyLock};

use tauri_specta::Event;

use super::session::{Emit, MAX_SESSIONS, SyncSessions};
use super::wire::SyncEvent;

/// The app's sync sessions. A `LazyLock` on Tauri's runtime, like the multi-rename
/// engine (`multi_rename/DETAILS.md`): the unit tests install nothing and still
/// reach it, and a test's own runtime would die while the static lives on. The test
/// build lifts the cap, since its cells share the store in parallel.
pub(crate) fn app_sync() -> &'static SyncSessions {
    static SESSIONS: LazyLock<SyncSessions> = LazyLock::new(|| {
        SyncSessions::new(
            tauri::async_runtime::handle().inner().clone(),
            if cfg!(test) { 1024 } else { MAX_SESSIONS },
        )
    });
    &SESSIONS
}

/// An emitter that sends each report as its typed Tauri event.
pub(crate) fn tauri_emit<R: tauri::Runtime>(app: tauri::AppHandle<R>) -> Emit {
    Arc::new(move |event: SyncEvent| {
        let sent = match event {
            SyncEvent::Walk(progress) => progress.emit(&app),
            SyncEvent::Content(progress) => progress.emit(&app),
        };
        if let Err(e) = sent {
            log::warn!(target: "sync::events", "Couldn't send a sync progress event: {e}");
        }
    })
}
