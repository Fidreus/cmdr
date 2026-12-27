//! Linux: a session manager ends its apps with a signal, and nothing asks first.

use tauri::AppHandle;

use super::AnswerOs;

pub(crate) fn install(_app: &AppHandle, _answer: AnswerOs) {}

/// Nothing ever hears "later" here.
pub(crate) fn answer_session_end(_may_end: bool) {}
