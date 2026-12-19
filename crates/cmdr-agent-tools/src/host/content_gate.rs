//! The `ContentGate` seam: where the host keeps agents' writes out. The rules are the host's
//! (`sensitive.rs` in the app: credentials, Cmdr's own data, autostart places, links followed), so
//! the crate asks and never decides. M8b1 adds the transfer checks beside `write_target`.

use std::future::Future;
use std::pin::Pin;

use serde::Serialize;

/// Why a place takes no new entry. A fact the host reports; the tools word the refusal.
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
    /// startup file, a startup folder) or a repository's hooks: an entry there runs later.
    Autostart,
    /// Nothing proves where the place is (a hung mount, no native spelling), so it fails closed.
    Unchecked,
}

/// The host's write-target rules.
pub trait ContentGate: Send + Sync {
    /// Whether a NEW entry may be made at `path` (app text: the folder joined with the entry's
    /// name), links followed. Checked for the real place, in a dry run too.
    fn write_target<'a>(
        &'a self,
        path: &'a str,
    ) -> Pin<Box<dyn Future<Output = Result<(), WriteTargetRefusal>> + Send + 'a>>;
}
