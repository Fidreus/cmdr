//! The rules file: `open-with-rules.json` in the app data dir, `{ "version": 1, "rules": [...] }`.
//!
//! Read on first use, not at startup: most sessions never open a file with Enter before Settings
//! does, and the read is one small local file. Cached after that, and every change is one locked
//! step that writes temp+rename through `crate::state_recovery`, so a file that won't read is set
//! aside (and the person told once), never saved over.
//!
//! One lock for the cache and the write: an edit's write can't land after a later edit's, and a
//! write is rare and tiny, so an Enter waiting on one waits milliseconds.

use std::path::{Path, PathBuf};
use std::sync::Mutex;

use serde::{Deserialize, Serialize};

use super::rules::tidy_loaded;
use super::{OpenRule, OpenRuleRefusal};
use crate::ignore_poison::IgnorePoison;
use crate::state_recovery::{StateFile, StateRead};

pub const FILENAME: &str = "open-with-rules.json";
const LOG_TARGET: &str = "open_rules";

/// The file's format. A file with another version is set aside, like any that won't read.
const VERSION: u32 = 1;

/// On-disk shape. Generic over the list so a write can serialize a borrowed slice.
#[derive(Serialize, Deserialize)]
struct Envelope<L> {
    version: u32,
    #[serde(default)]
    rules: L,
}

/// The rules. Pointed at its file at startup (`attach`), read on first use.
pub static OPEN_RULES: RuleStore = RuleStore::new();

/// What an edit did: the list after, and whether it changed (and so was written).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Edited {
    pub rules: Vec<OpenRule>,
    pub changed: bool,
}

/// Declared once as [`OPEN_RULES`]; tests make their own.
pub struct RuleStore {
    state: Mutex<State>,
}

struct State {
    /// Where the file lives. `None` before startup attached it (and in tests that don't): the
    /// list then lives in memory only, starting empty.
    path: Option<PathBuf>,
    /// `None` until the first read.
    rules: Option<Vec<OpenRule>>,
}

impl State {
    fn rules(&mut self) -> &mut Vec<OpenRule> {
        let path = self.path.as_deref();
        self.rules.get_or_insert_with(|| path.map(read).unwrap_or_default())
    }
}

impl Default for RuleStore {
    fn default() -> Self {
        Self::new()
    }
}

impl RuleStore {
    pub const fn new() -> Self {
        Self {
            state: Mutex::new(State {
                path: None,
                rules: None,
            }),
        }
    }

    /// Points the store at its file. The next use reads it.
    pub fn attach_at(&self, path: PathBuf) {
        let mut state = self.state.lock_ignore_poison();
        state.path = Some(path);
        state.rules = None;
    }

    /// [`Self::attach_at`] the app data dir's file. Call once at startup; reads nothing.
    pub fn attach<R: tauri::Runtime>(&self, app: &tauri::AppHandle<R>) {
        match crate::config::resolved_app_data_dir(app) {
            Ok(dir) => self.attach_at(dir.join(FILENAME)),
            Err(e) => log::warn!(target: LOG_TARGET, "No app data dir for the open rules, so they live in memory: {e}"),
        }
    }

    /// Every rule, in list order.
    pub fn rules(&self) -> Vec<OpenRule> {
        self.state.lock_ignore_poison().rules().clone()
    }

    /// The rule a file with this extension key opens by (`open_with::extension_cache_key`).
    pub fn rule_for_extension(&self, extension_key: &str) -> Option<OpenRule> {
        let mut state = self.state.lock_ignore_poison();
        super::rules::rule_for_extension(state.rules(), extension_key).cloned()
    }

    /// Runs `change` on the list as ONE locked step. A refusal changes nothing; a change that
    /// leaves the list as it was writes nothing.
    pub fn edit(
        &self,
        op: &str,
        change: impl FnOnce(&mut Vec<OpenRule>) -> Result<(), OpenRuleRefusal>,
    ) -> Result<Edited, OpenRuleRefusal> {
        let mut state = self.state.lock_ignore_poison();
        let mut next = state.rules().clone();
        change(&mut next)?;
        let changed = next != *state.rules();
        if changed {
            if let Some(path) = state.path.as_deref()
                && let Err(e) = write(path, &next)
            {
                log::warn!(target: LOG_TARGET, "Couldn't write the open rules after {op}: {e}");
            }
            state.rules = Some(next.clone());
        }
        Ok(Edited { rules: next, changed })
    }
}

/// Reads the list at `path`. No file is no rules. A file that won't read or parse, or carries
/// another version, is set aside and the list starts empty: the person's rules are in the copy.
/// A rule that reads but breaks the list's invariant is tidied here, with a log line.
fn read(path: &Path) -> Vec<OpenRule> {
    let tmp = path.with_extension("json.tmp");
    if tmp.exists() {
        // A killed write's leftover, so it can't shadow a later one.
        let _ = std::fs::remove_file(&tmp);
    }
    let read = crate::state_recovery::read_state_file(path, StateFile::OpenWithRules, |bytes| {
        match serde_json::from_slice::<Envelope<Vec<OpenRule>>>(bytes) {
            Ok(envelope) if envelope.version == VERSION => Ok(envelope),
            Ok(envelope) => Err(format!("version {}, expected {VERSION}", envelope.version)),
            Err(e) => Err(e.to_string()),
        }
    });
    match read {
        StateRead::Read(envelope) => {
            let (rules, dropped) = tidy_loaded(envelope.rules);
            if dropped > 0 {
                log::warn!(
                    target: LOG_TARGET,
                    "Dropped {dropped} open-rule entries that weren't plain extensions, repeated one, or left a rule empty"
                );
            }
            rules
        }
        StateRead::Missing | StateRead::SetAside | StateRead::Held => Vec::new(),
    }
}

fn write(path: &Path, rules: &[OpenRule]) -> Result<(), crate::state_recovery::StateWriteError> {
    let envelope = Envelope {
        version: VERSION,
        rules,
    };
    let json = serde_json::to_string_pretty(&envelope).map_err(std::io::Error::other)?;
    crate::state_recovery::write_state_file(path, &json)
}
