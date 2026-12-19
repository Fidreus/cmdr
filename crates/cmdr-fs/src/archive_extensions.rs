//! The person's edits to which names Cmdr browses as archives (Settings › Opening
//! files): the runtime half of the suffix vocabulary in [`archive_format`](crate::archive_format).
//!
//! The built-in table there is fixed; this module holds what the person changed on
//! top of it ([`ArchiveExtensionOverrides`], as the frontend folds its three rows),
//! compiled into an [`ArchiveExtensions`] table. Every name question in
//! `archive_format` reads the ONE process-wide table ([`set_archive_extensions`]
//! swaps it), and the pure core it delegates to takes the table as a parameter, so a
//! test builds its own and never touches the global.
//!
//! ❗ An ADDED extension has no format by name: [`NameVerdict::Added`] means "list it
//! as an archive and split a path there, but only its bytes say which format it is".
//! `cmdr-archive`'s confirm sniffs every format for it and the host registers the
//! format it found; a name with no confirmed format stays a plain file.
//! `crates/cmdr-fs/DETAILS.md` § "Archive extensions the person edits".

use std::sync::{PoisonError, RwLock};

use serde::{Deserialize, Serialize};

use crate::archive_format::{ArchiveFormat, SNIFFED_SUFFIXES, SUFFIXES};

/// The person's edits to which names Cmdr browses as archives (Settings › Opening files).
// DEFAULT-OK: no edits is the built-in table, exactly what a fresh install and the demo browse.
#[derive(Clone, Debug, Default, Serialize, Deserialize, specta::Type, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct ArchiveExtensionOverrides {
    /// Extensions NOT in the built-in table that the person added to the Archives or Docs & packs row:
    /// listed as archives (`is_archive`), boundary candidates, format decided by bytes at confirm.
    pub added: Vec<String>,
    /// Built-in archive/document extensions that are in NEITHER row any more: plain files everywhere.
    pub removed: Vec<String>,
}

/// What a file NAME says about being a browsable archive, before any byte is read.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NameVerdict {
    /// A built-in suffix: the name says which format, and the confirm checks that
    /// format's magic.
    Known(ArchiveFormat),
    /// A suffix the person added: an archive candidate whose format ONLY its bytes
    /// can say. ❌ Never default it to a format (a `Zip` guess would make any file
    /// with the name writable through the archive-edit flow).
    Added,
}

/// The suffix table in force: the built-in one, less what the person removed, plus
/// what they added. Built only by [`from_overrides`](Self::from_overrides), so every
/// entry is normalized (`.ktmod`: a leading dot, lowercase, each once).
// DEFAULT-OK: the empty table is `BUILT_IN`, the built-in suffixes with nothing added or removed.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ArchiveExtensions {
    /// Added suffixes with their dot, none built-in, longest first.
    added: Vec<String>,
    /// Built-in suffixes (exactly as the built-in table spells them) the person removed.
    removed: Vec<&'static str>,
}

impl ArchiveExtensions {
    /// The built-in table with no edits: what the browser demo and a fresh install use.
    pub const BUILT_IN: Self = Self {
        added: Vec::new(),
        removed: Vec::new(),
    };

    /// The table `overrides` describe. Quietly drops what can't be a suffix: an empty
    /// or path-like entry, one with whitespace or a control character, an `.exe` (the
    /// sniff-confirmed self-extracting tier owns it), and an "added" entry that is
    /// built-in already. A built-in that's both added and removed stays an archive.
    pub fn from_overrides(overrides: &ArchiveExtensionOverrides) -> Self {
        let added_norm: Vec<String> = overrides.added.iter().filter_map(|x| normalized(x)).collect();
        let mut added: Vec<String> = added_norm
            .iter()
            .filter(|suffix| built_in_suffix(suffix).is_none())
            .cloned()
            .collect();
        added.sort_by(|a, b| b.len().cmp(&a.len()).then_with(|| a.cmp(b)));
        added.dedup();
        let mut removed: Vec<&'static str> = overrides
            .removed
            .iter()
            .filter_map(|x| normalized(x))
            .filter(|suffix| !added_norm.contains(suffix))
            .filter_map(|suffix| built_in_suffix(&suffix))
            .collect();
        removed.sort_unstable();
        removed.dedup();
        Self { added, removed }
    }

    /// Whether this is the built-in table, unedited.
    pub fn is_built_in(&self) -> bool {
        self.added.is_empty() && self.removed.is_empty()
    }

    /// What `name` says under this table (see [`crate::archive_format::archive_name_verdict`]).
    pub fn verdict(&self, name: &str) -> Option<NameVerdict> {
        crate::archive_format::matching_suffix_in(self, name).map(|(_, verdict)| verdict)
    }

    /// The format `name` denotes under this table: `None` for a non-archive AND for an
    /// [added](NameVerdict::Added) name, whose format only its bytes can say.
    pub fn format_for_name(&self, name: &str) -> Option<ArchiveFormat> {
        match self.verdict(name)? {
            NameVerdict::Known(format) => Some(format),
            NameVerdict::Added => None,
        }
    }

    /// Whether `name` is a browsable-archive candidate under this table, a built-in
    /// or an added suffix alike.
    pub fn names_archive(&self, name: &str) -> bool {
        self.verdict(name).is_some()
    }

    /// The added suffixes, dot included, longest first.
    pub(crate) fn added(&self) -> &[String] {
        &self.added
    }

    /// Whether the built-in `suffix` (as the built-in table spells it) was removed.
    pub(crate) fn removes(&self, suffix: &str) -> bool {
        self.removed.contains(&suffix)
    }
}

/// `.ext` for a person's entry (`ktmod`, `.KTMOD`, ` tar.gz `), or `None` when it
/// can't be a suffix. Lowercased by Unicode rules, as the frontend lowercases it.
fn normalized(entry: &str) -> Option<String> {
    let bare = entry.trim().trim_start_matches('.').to_lowercase();
    let valid = !bare.is_empty()
        && !bare.ends_with('.')
        && !bare.contains("..")
        && !bare
            .chars()
            .any(|c| c == '/' || c == '\\' || c.is_whitespace() || c.is_control());
    let suffix = format!(".{bare}");
    let sniffed = SNIFFED_SUFFIXES.iter().any(|(tier, _)| suffix.ends_with(tier));
    (valid && !sniffed).then_some(suffix)
}

/// Whether `extension` (bare, `cbr`; any case, a leading dot allowed) is a row of the
/// built-in suffix table: what the settings fold asks to tell an added extension from
/// a built-in one.
pub fn is_built_in_archive_extension(extension: &str) -> bool {
    normalized(extension).is_some_and(|suffix| built_in_suffix(&suffix).is_some())
}

/// The built-in table's spelling of `suffix`, when it's one of its rows.
fn built_in_suffix(suffix: &str) -> Option<&'static str> {
    SUFFIXES.iter().map(|(row, _)| *row).find(|row| *row == suffix)
}

/// The one table every name question reads. Starts as the built-in table, so a host
/// that never sets it (the browser demo, a test, a tool) keeps today's names.
static TABLE: RwLock<ArchiveExtensions> = RwLock::new(ArchiveExtensions::BUILT_IN);

/// Puts the table `overrides` describe in force for every later name question:
/// `is_archive` on the next listing, every boundary split, every confirm. Answers
/// whether anything changed, so the host re-lists only when it did.
pub fn set_archive_extensions(overrides: &ArchiveExtensionOverrides) -> bool {
    let next = ArchiveExtensions::from_overrides(overrides);
    let mut table = TABLE.write().unwrap_or_else(PoisonError::into_inner);
    if *table == next {
        return false;
    }
    *table = next;
    true
}

/// Runs `question` against the table in force. The one reader of the global.
pub(crate) fn with_table<R>(question: impl FnOnce(&ArchiveExtensions) -> R) -> R {
    question(&TABLE.read().unwrap_or_else(PoisonError::into_inner))
}

#[cfg(test)]
#[path = "archive_extensions_test.rs"]
mod tests;
