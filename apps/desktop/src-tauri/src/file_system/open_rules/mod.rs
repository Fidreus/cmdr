//! Cmdr's own "open with this app" rules (#729): a list of extension → app rules that Enter,
//! double-click, and MCP's `open_under_cursor` follow before asking LaunchServices, whatever the
//! system's own default is. Total Commander's "internal associations", and Finder's "Change
//! All…" without touching the system's setting.
//!
//! - `rules.rs`: the pure list rules (normalizing extensions, save, remove, "always open .ext
//!   with", matching), tested on every OS.
//! - `store.rs`: `open-with-rules.json` in the app data dir, read lazily through
//!   `crate::state_recovery`, cached, written temp+rename.
//! - `host.rs`: what the app asks: the rule for a file, the views Settings shows, a change and
//!   its `open-rules-changed` broadcast, the app chooser, and the open panel.
//! - `platform/`: each OS's answers. macOS finds a rule's app (bundle id, else saved path,
//!   `platform/resolve.rs`) through LaunchServices; Linux offers no rules, and Windows is #729's
//!   O4, so both find no app and list none (`openWithRules` is off there).
//!
//! `file_system/DETAILS.md` § "Open rules" has the decisions.

pub mod host;
pub mod platform;
pub mod rules;
pub mod store;

#[cfg(test)]
mod rules_test;
#[cfg(test)]
mod store_test;

use std::path::PathBuf;

use serde::{Deserialize, Serialize};

pub use store::OPEN_RULES;

// The macOS context menu's "Cmdr rule for .ext files" is the only caller outside tests, so off macOS
// nothing else names it.
type SetForExtension = fn(&mut Vec<OpenRule>, &str, Option<RuleApp>) -> Result<(), OpenRuleRefusal>;
const _: SetForExtension = rules::set_for_extension;

/// One rule: these extensions open with this app.
#[derive(Clone, Debug, Serialize, Deserialize, specta::Type, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct OpenRule {
    /// Lowercase, no leading dot, deduplicated, non-empty, in the order the person typed them
    /// (`open_with::extension_cache_key`'s form, so a file's key matches as is).
    pub extensions: Vec<String>,
    pub app: RuleApp,
}

/// The app a rule names. macOS: the bundle id first, the path as the fallback.
#[derive(Clone, Debug, Serialize, Deserialize, specta::Type, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct RuleApp {
    /// `None` for a bundle without one, which then only the path finds.
    pub bundle_id: Option<String>,
    /// Absolute `.app` path when picked: the fallback, and what the name came from. Native, as
    /// the open panel or LaunchServices handed it over.
    pub path: PathBuf,
    /// The name Finder shows, as it was when picked: what a toast calls the app once it's gone.
    pub display_name: String,
}

/// A rule as Settings shows it: the rule plus where its app is now.
#[derive(Clone, Debug, Serialize, Deserialize, specta::Type, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct OpenRuleView {
    pub rule: OpenRule,
    /// The app's current path, or `None` when neither the bundle id nor the saved path finds it.
    pub resolved_path: Option<PathBuf>,
    /// The app's icon as a WebP data URL, when it's found and has one.
    pub icon: Option<String>,
}

/// An app that opens every extension asked about, for the Settings editor's app chooser. `app`
/// goes into an `OpenRule` as is.
#[derive(Clone, Debug, Serialize, Deserialize, specta::Type, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct OpenRuleAppChoice {
    pub app: RuleApp,
    /// WebP data URL, when the bundle has a readable icon.
    pub icon: Option<String>,
    /// Whether macOS opens every one of those extensions in this app by default.
    pub is_default: bool,
}

/// Why changing the rules was refused. Nothing is written.
#[derive(Clone, Debug, Serialize, specta::Type, PartialEq, Eq)]
#[serde(tag = "kind", rename_all = "camelCase", rename_all_fields = "camelCase")]
pub enum OpenRuleRefusal {
    /// The rule has no extensions.
    NoExtensions,
    /// An entry isn't a plain extension: empty, a `/` or `.` inside (a file's key is its last
    /// dot's tail, so `tar.gz` could never match), whitespace or a control character inside, or
    /// longer than any filename. `extension` is the entry as sent.
    BadExtension { extension: String },
    /// This extension already belongs to another rule, at `rule_index` in the list.
    ExtensionTaken { extension: String, rule_index: u32 },
    /// The index names no rule.
    IndexOutOfRange,
}

/// `open-rules-changed`: the rules changed (Settings, the "Cmdr rule for .ext files" menu), so every
/// window showing them reads this list.
#[derive(Debug, Clone, Serialize, Deserialize, specta::Type, tauri_specta::Event)]
#[serde(rename_all = "camelCase")]
pub struct OpenRulesChanged {
    /// Every rule, in list order, as `open_rules_list` answers it.
    pub rules: Vec<OpenRuleView>,
}

/// `open-rule-set-by-menu`: the context menu's "Cmdr rule for .ext files" (or its "Stop") just
/// changed a rule, so the main window says so in a toast with a way to Settings.
#[derive(Debug, Clone, Serialize, Deserialize, specta::Type, tauri_specta::Event)]
#[serde(rename_all = "camelCase")]
pub struct OpenRuleSetByMenu {
    /// Lowercase, no dot.
    pub extension: String,
    /// The app now always opening it, or `None` when the rule was stopped.
    pub app_name: Option<String>,
}

/// What a rule says about opening one file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RuleOpen {
    /// No rule names the file's extension: its default app opens it.
    NoRule,
    /// A rule names it, and its app is here.
    App(PathBuf),
    /// A rule names it, and its app is gone: nothing opens.
    Missing { extension: String, app_name: String },
}
