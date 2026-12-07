//! Windows: no open rules yet (`openWithRules` is off), so no rule app is ever found and none
//! listed. TODO(#729, O4): find a rule app through the Shell's handlers (`assoc::handlers`, as
//! `open_with_windows.rs` does), list them per extension, and pick with "Choose another app".

use std::path::{Path, PathBuf};

use super::super::{OpenRuleAppChoice, RuleApp};

pub(crate) fn find_app(_app: &RuleApp) -> Option<PathBuf> {
    None
}

pub(crate) fn app_icon(_app_path: &Path) -> Option<String> {
    None
}

pub(crate) fn app_choices(_extensions: &[String]) -> Vec<OpenRuleAppChoice> {
    Vec::new()
}

pub(crate) fn pick_app(_app: &tauri::AppHandle) -> Option<RuleApp> {
    None
}
