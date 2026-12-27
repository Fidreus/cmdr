//! How the OS itself asks Cmdr to quit (`docs/guides/platform-seams.md`).

use tauri::AppHandle;

use super::OsQuitAnswer;

#[cfg_attr(target_os = "macos", path = "macos.rs")]
#[cfg_attr(target_os = "linux", path = "linux.rs")]
#[cfg_attr(target_os = "windows", path = "windows.rs")]
mod imp;

/// Answers a quit the OS asks for. The flag: the computer logs out, restarts, or shuts down.
pub(crate) type AnswerOs = fn(&AppHandle, bool) -> OsQuitAnswer;

/// Every arm answers with these signatures (`docs/guides/platform-seams.md` § The shape).
fn _signatures() {
    let _: fn(&AppHandle, AnswerOs) = install;
    let _: fn(bool) = answer_session_end;
}

/// Has the OS ask `answer` before it ends Cmdr, where it can ask at all. On the main thread, once the app
/// runs.
pub(super) use imp::install;

/// The late answer to a session's end that heard [`OsQuitAnswer::Later`]: `true` lets it go on and ends
/// Cmdr, `false` calls it off.
pub(super) use imp::answer_session_end;
