//! The `ContentGate` seam: where the host keeps agents' writes away from what must stay out of
//! reach. The rules are the host's (`sensitive.rs` in the app: credentials, Cmdr's own data,
//! autostart places, links followed), so the crate asks and never decides.
//!
//! Six questions, one per way a write can reach protected ground:
//!
//! - [`ContentGate::write_target`]: may a NEW entry appear at this place?
//! - [`ContentGate::write_source`]: may this item be acted on? A copy, move, compress, or rename
//!   out of a protected place is a read by another name.
//! - [`ContentGate::place_identity`]: where is this place PHYSICALLY? A destination is held to it
//!   from the plan to the start, so a link swapped in meanwhile can't redirect the write.
//! - [`ContentGate::holds_under`]: what protected ground could sit under a place, by the rules'
//!   anchors? A source that moves takes it along; a folder landing there merges into it.
//! - [`ContentGate::sits_in`]: which entries inside a transferred or compressed folder stay
//!   out, where they sit? The engine asks it through [`leave_out_hook`].
//! - [`ContentGate::lands_in`]: which entries stay out where they'd LAND (a folder merging into a
//!   repo lands its `.git/hooks`)? Through the same hook.

use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;

use cmdr_fs::app_path::AppPath;
use cmdr_fs::file_identity::FileId;
use cmdr_operations::host::{Grounds, ProtectedEntries};
use serde::Serialize;

/// Why a place is off limits. A fact the host reports; the tools word the refusal.
#[derive(Serialize, Debug, Clone, Copy, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum WriteTargetRefusal {
    /// SSH, GPG, cloud, and tool credentials, the OS credential stores, and password managers.
    Credentials,
    /// A browser's profile.
    BrowserData,
    /// Mail, messages, and notes.
    MessageStore,
    /// Cmdr's own data: tokens, databases, the agent's memory.
    CmdrData,
    /// A place a program starts from by itself (a launch agent, an autostart entry, a shell's
    /// startup file, a startup folder) or a repository's hooks: an entry there runs later. Only
    /// a target answers this; a source in such a place isn't protected from being moved away.
    Autostart,
    /// Nothing proves where the place is (a hung mount, no native spelling), so it fails closed.
    Unchecked,
}

/// Where a place physically is, as the host reads it at one moment.
///
/// Compared whole: the same place reads equal, and a link swapped in, a folder replaced by
/// another, or a mount that came or went reads different. A destination's identity rides the
/// write's plan and is read again at the start.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PlaceIdentity {
    /// A place on this computer's disks: the path with every link followed (the longest part that
    /// exists, resolved, plus the rest), and the node that longest existing part is (device and
    /// inode). `node` is `None` where the filesystem gives no usable id.
    Disk {
        /// The resolved path, as the host spells it.
        real: String,
        /// Which node the existing part is.
        node: Option<FileId>,
    },
    /// A place no real path reaches (a phone, a server, a place inside an archive). It carries no
    /// identity of its own: the plan pins the place's text, so comparing two reads is vacuous and
    /// the volume's own refusals (a dropped share) are what hold it.
    Named,
}

/// A boxed future, so the trait stays object safe. A host writes it out in full: `Pin<Box<dyn Future<Output = T> + Send + 'a>>`.
type GateFuture<'a, T> = Pin<Box<dyn Future<Output = T> + Send + 'a>>;

/// The host's rules for agents' writes.
pub trait ContentGate: Send + Sync {
    /// Whether a NEW entry may be made at `path` (app text: the folder joined with the entry's
    /// name), links followed. Checked for the real place, in a dry run too.
    fn write_target<'a>(&'a self, path: &'a str) -> GateFuture<'a, Result<(), WriteTargetRefusal>>;

    /// Whether the item at `path` (app text) may be copied, moved, trashed, compressed, or
    /// renamed. Links followed, the item's own last name included: a link into a protected place
    /// is a way to it. Never answers [`WriteTargetRefusal::Autostart`].
    fn write_source<'a>(&'a self, path: &'a str) -> GateFuture<'a, Result<(), WriteTargetRefusal>>;

    /// Where `path` (app text) physically is now. `Err(Unchecked)` when nothing proves it (a hung
    /// mount, no native spelling): the write fails closed.
    fn place_identity<'a>(&'a self, path: &'a str) -> GateFuture<'a, Result<PlaceIdentity, WriteTargetRefusal>>;

    /// Every kind of protected ground that could sit UNDER `path` (app text), links followed:
    /// moving, trashing, or renaming it takes that ground along (the rules are anchored, so a
    /// protected name loses its protection when its parent moves), and a folder landing at it
    /// merges into it. Empty for a path nothing protected passes through. `CmdrData` only where
    /// Cmdr's real data dir sits under the path: no agent moves or trashes that, whoever agrees.
    fn holds_under<'a>(&'a self, path: &'a str) -> GateFuture<'a, Result<Vec<WriteTargetRefusal>, WriteTargetRefusal>>;

    /// What protected ground the entry at `path` (on the SOURCE volume, as it spells it) is where
    /// it sits, so a copy, a move, or a compress leaves it out. Pure and quick: it runs once per
    /// folder and per file the walk meets, by name. A link is judged as the link here; the engine
    /// never follows one inside an agent's tree (one it can't land as a link stays at the source,
    /// counted `link`), and a move that renames walks with this first and refuses instead of
    /// carrying a hit nobody agreed to.
    fn sits_in(&self, path: &AppPath, is_directory: bool) -> Grounds;

    /// What ground an entry LANDING at `path` (on the DESTINATION volume, as it spells it) would be
    /// in: [`Self::write_target`]'s rules by name, unresolved (autostart places and a repository's
    /// hooks, the read rules, Cmdr's data). Pure and quick, like [`Self::sits_in`]: a folder merging
    /// into an existing tree lands each child here.
    fn lands_in(&self, path: &AppPath, is_directory: bool) -> Grounds;
}

/// The engine's protected-entries hook, answered by `gate`: install it when the host builds its
/// engine (`OperationsBuilder::protected_entries`), so an agent's transferred or compressed folder
/// leaves out what the gate names where it sits ([`ContentGate::sits_in`]) or where it would
/// land ([`ContentGate::lands_in`]), and counts it as `protected`.
pub fn leave_out_hook(gate: Arc<dyn ContentGate>) -> Arc<dyn ProtectedEntries> {
    Arc::new(LeaveOut(gate))
}

struct LeaveOut(Arc<dyn ContentGate>);

impl ProtectedEntries for LeaveOut {
    fn sits_in(&self, path: &AppPath, is_directory: bool) -> Grounds {
        self.0.sits_in(path, is_directory)
    }

    fn lands_in(&self, path: &AppPath, is_directory: bool) -> Grounds {
        self.0.lands_in(path, is_directory)
    }
}
