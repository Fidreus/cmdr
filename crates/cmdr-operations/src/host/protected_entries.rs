//! Which entries an agent's transfer leaves out because they're protected:
//! credentials, Cmdr's own data, and (where they'd land) autostart places.
//! Cmdr's answer is the sensitive rules (`tools/sensitive.rs`, through the
//! agent tools' `ContentGate`); a host that gives none protects nothing.

use cmdr_fs::app_path::AppPath;

/// The host's protected-entries check.
///
/// Asked only for an operation started with `StartAnswers` (an agent's): per
/// FOLDER a walk is about to enter and per FILE it's about to land, ❌ never per
/// chunk, and ❌ never of a selected source (the agent tools gate those). A hit
/// is left out, whole (a folder with its subtree), and named in the skip list as
/// `protected`. A move that renames can't leave anything out, so it asks both
/// questions of its whole tree first and refuses on a hit
/// (`crate::carried_protected`).
///
/// A symlink is judged as the link, by name: the engine never follows one
/// inside an agent's tree (a link it can't land as a link stays at the source,
/// counted `link`), so ❌ don't follow it to decide.
pub trait ProtectedEntries: Send + Sync {
    /// Whether the entry at `path` (on the operation's SOURCE volume, as that
    /// volume spells it) must stay out. `is_directory` is the listing's own
    /// word.
    fn is_protected(&self, path: &AppPath, is_directory: bool) -> bool;

    /// Whether an entry LANDING at `path` (on the DESTINATION volume, as that
    /// volume spells it) must stay out: a place an agent may not put a new entry
    /// (an autostart place, a repository's hooks, credentials, Cmdr's data). A
    /// folder merging into an existing tree lands each child here, so judging
    /// only the top-level name would let `app/.git/hooks/x` merge into a repo.
    fn lands_protected(&self, path: &AppPath, is_directory: bool) -> bool;
}
