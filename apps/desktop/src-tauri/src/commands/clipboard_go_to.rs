//! What "Go to folder" takes from the clipboard when it opens.

use super::clipboard::off_runtime;
use crate::clipboard::{self, ClipboardFilesError};

/// [`super::clipboard::read_clipboard_text`] for the box of "Go to folder": `None` as well when the text is only what
/// stands beside files copied or cut in Cmdr, local ones or a server's or a phone's. Those are on
/// their way to another folder, so their own path is no place to go. "Copy path" and another app's
/// text come through.
#[tauri::command]
#[specta::specta]
pub async fn read_clipboard_text_to_go_to(app: tauri::AppHandle) -> Result<Option<String>, ClipboardFilesError> {
    off_runtime(move || {
        let text =
            clipboard::platform::read_text(app.clone()).map_err(|detail| ClipboardFilesError::Unexpected { detail })?;
        // A clipboard that won't say what files it holds (Linux has no file reader) has only text.
        let carries_remote_files =
            clipboard::platform::read_remote_entry(app.clone()).is_ok_and(|entry| entry.is_some());
        let files = clipboard::platform::read_file_urls(app)
            .map(|held| held.paths)
            .unwrap_or_default();
        Ok(clipboard::own_files::text_to_go_to(text, &files, carries_remote_files))
    })
    .await
}
