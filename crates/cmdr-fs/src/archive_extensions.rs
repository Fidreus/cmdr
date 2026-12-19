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

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, PoisonError, RwLock};

use serde::{Deserialize, Serialize};

use crate::archive_format::{ArchiveFormat, SNIFFED_SUFFIXES, SUFFIXES};

/// The person's edits to which names Cmdr browses as archives (Settings › Opening files).
// DEFAULT-OK: no edits is the built-in table, exactly what a fresh install and the demo browse.
#[derive(Clone, Debug, Default, Serialize, Deserialize, specta::Type, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct ArchiveExtensionOverrides {
    /// Extensions NOT in the built-in table that the person added to the Archives row: listed
    /// as archives (`is_archive`), boundary candidates, format decided by bytes at confirm.
    pub added_archives: Vec<String>,
    /// Extensions NOT in the built-in table that the person added to the Docs & packs row: the
    /// same, and a zip among them is a DOCUMENT (`ArchiveFormat::Ooxml`), with a document's
    /// guards when it's edited.
    pub added_documents: Vec<String>,
    /// Built-in archive/document extensions that are in NEITHER row any more: plain files everywhere.
    pub removed: Vec<String>,
}

/// Which row a person added an extension to, which decides what a zip with that name is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AddedKind {
    /// The Archives row: a zip with the name is an archive the person assembled.
    Archive,
    /// The Docs & packs row: a zip with the name is a document or app package.
    Document,
}

impl AddedKind {
    /// The format a file with an added name registers as, given the format its bytes
    /// were `detected` as: a zip in the Docs & packs row is a document
    /// ([`ArchiveFormat::Ooxml`]), and everything else is what the bytes say.
    pub fn registered_format(self, detected: ArchiveFormat) -> ArchiveFormat {
        match (self, detected) {
            (AddedKind::Document, ArchiveFormat::Zip) => ArchiveFormat::Ooxml,
            _ => detected,
        }
    }

    /// Whether `registered` is a format a name of this kind can be registered as: what a
    /// route re-checks before it registers, so a confirm that ran on an older table
    /// can't leave a stale route behind.
    pub fn admits(self, registered: ArchiveFormat) -> bool {
        !matches!(
            (self, registered),
            (AddedKind::Archive, ArchiveFormat::Ooxml) | (AddedKind::Document, ArchiveFormat::Zip)
        )
    }
}

/// What a file NAME says about being a browsable archive, before any byte is read.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NameVerdict {
    /// A built-in suffix: the name says which format, and the confirm checks that
    /// format's magic.
    Known(ArchiveFormat),
    /// A suffix the person added, in the row `AddedKind` names: an archive candidate
    /// whose format ONLY its bytes can say. ❌ Never default it to a format (a `Zip`
    /// guess would make any file with the name writable through the archive-edit flow).
    Added(AddedKind),
}

impl NameVerdict {
    /// Whether a file whose name gave this verdict can be registered as `format`:
    /// a built-in name only as its own format, an added one as any format its row admits
    /// ([`AddedKind::admits`]).
    pub fn admits(self, format: ArchiveFormat) -> bool {
        match self {
            NameVerdict::Known(known) => known == format,
            NameVerdict::Added(kind) => kind.admits(format),
        }
    }
}

/// The suffix table in force: the built-in one, less what the person removed, plus
/// what they added. Built only by [`from_overrides`](Self::from_overrides), so every
/// entry is normalized (`.ktmod`: a leading dot, lowercase, each once).
// DEFAULT-OK: the empty table is `BUILT_IN`, the built-in suffixes with nothing added or removed.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ArchiveExtensions {
    /// Added suffixes with their dot and row, none built-in, longest first.
    added: Vec<(String, AddedKind)>,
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
    /// built-in already. A built-in that's both added and removed stays an archive. An
    /// extension in both added lists (a hand edit; the frontend refuses it) is a
    /// document, the kind with the guards.
    pub fn from_overrides(overrides: &ArchiveExtensionOverrides) -> Self {
        let documents: Vec<String> = overrides.added_documents.iter().filter_map(|x| normalized(x)).collect();
        let archives: Vec<String> = overrides.added_archives.iter().filter_map(|x| normalized(x)).collect();
        let mut added: Vec<(String, AddedKind)> = documents
            .iter()
            .map(|suffix| (suffix.clone(), AddedKind::Document))
            .chain(
                archives
                    .iter()
                    .filter(|suffix| !documents.contains(suffix))
                    .map(|suffix| (suffix.clone(), AddedKind::Archive)),
            )
            .filter(|(suffix, _)| built_in_suffix(suffix).is_none())
            .collect();
        added.sort_by(|(a, _), (b, _)| b.len().cmp(&a.len()).then_with(|| a.cmp(b)));
        added.dedup_by(|(a, _), (b, _)| a == b);
        let mut removed: Vec<&'static str> = overrides
            .removed
            .iter()
            .filter_map(|x| normalized(x))
            .filter(|suffix| !documents.contains(suffix) && !archives.contains(suffix))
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
            NameVerdict::Added(_) => None,
        }
    }

    /// Whether `name` is a browsable-archive candidate under this table, a built-in
    /// or an added suffix alike.
    pub fn names_archive(&self, name: &str) -> bool {
        self.verdict(name).is_some()
    }

    /// The added suffixes, dot included, with their rows, longest first.
    pub(crate) fn added(&self) -> &[(String, AddedKind)] {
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

/// The one table every name question reads, behind an `Arc` so a reader can take a
/// snapshot and hold it across a whole route. Starts as the built-in table, so a host
/// that never sets it (the browser demo, a test, a tool) keeps today's names.
static TABLE: RwLock<Option<Arc<ArchiveExtensions>>> = RwLock::new(None);

/// The built-in table, for a reader of [`TABLE`] while it holds no edits.
static BUILT_IN: ArchiveExtensions = ArchiveExtensions::BUILT_IN;

/// Bumped on every change to [`TABLE`]: what a listing read compares to tell that the
/// names it decided on changed under it.
static GENERATION: AtomicU64 = AtomicU64::new(0);

/// Puts the table `overrides` describe in force for every later name question:
/// `is_archive` on the next listing, every boundary split, every confirm. Answers
/// whether anything changed, so the host re-lists only when it did.
pub fn set_archive_extensions(overrides: &ArchiveExtensionOverrides) -> bool {
    let next = ArchiveExtensions::from_overrides(overrides);
    let mut table = TABLE.write().unwrap_or_else(PoisonError::into_inner);
    let current = table.as_deref().unwrap_or(&BUILT_IN);
    if *current == next {
        return false;
    }
    *table = (!next.is_built_in()).then(|| Arc::new(next));
    GENERATION.fetch_add(1, Ordering::AcqRel);
    true
}

/// A snapshot of the table in force, for a caller that asks several questions and
/// needs them to agree (a route, a confirm), or hands the table on.
pub fn archive_extensions() -> Arc<ArchiveExtensions> {
    TABLE
        .read()
        .unwrap_or_else(PoisonError::into_inner)
        .clone()
        .unwrap_or_else(|| Arc::new(ArchiveExtensions::BUILT_IN))
}

/// How many times the table in force changed this session: a reader that started
/// before a change sees a different number after it.
pub fn archive_extensions_generation() -> u64 {
    GENERATION.load(Ordering::Acquire)
}

/// Runs `question` against the table in force. The one reader of the global on the
/// hot path (`is_archive` per listing row): no clone, and no allocation while the
/// table is the built-in one.
pub(crate) fn with_table<R>(question: impl FnOnce(&ArchiveExtensions) -> R) -> R {
    let table = TABLE.read().unwrap_or_else(PoisonError::into_inner);
    question(table.as_deref().unwrap_or(&BUILT_IN))
}

#[cfg(test)]
#[path = "archive_extensions_test.rs"]
mod tests;
