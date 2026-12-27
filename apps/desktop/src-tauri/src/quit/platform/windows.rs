//! Windows: `WM_QUERYENDSESSION` asks at sign-out, but tao passes no such question on, so nothing is held then.

use tauri::AppHandle;

use super::AnswerOs;

pub(crate) fn install(_app: &AppHandle, _answer: AnswerOs) {}

/// Nothing ever hears "later" here.
pub(crate) fn answer_session_end(_may_end: bool) {}
