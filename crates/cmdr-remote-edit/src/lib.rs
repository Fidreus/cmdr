// The lint set this crate is held to lives in the workspace root's
// `[workspace.lints]`, opted into by `Cargo.toml`'s `lints.workspace = true`.
// `unused_crate_dependencies` can't go with them: it's judged per compilation
// unit, so it belongs on the lib alone. `missing_docs` and `unreachable_pub` are
// this crate's own contract, as in every crate whose surface is capped.
#![warn(unused_crate_dependencies)]
#![warn(unreachable_pub)]
#![deny(missing_docs)]

//! Editing a server's file in the person's own app: what one editing session is, what each event does
//! to it, and what it keeps on disk.
//!
//! - [`Session`]: a pure reducer. [`Session::step`] takes an event, the time, and the settings, and
//!   answers with the next session and the [`Effect`]s the host runs.
//! - [`SessionStore`]: the working copy, the record, and the outgoing snapshots of each session, plus
//!   what to do with the ones a last run left ([`SessionStore::found_at_launch`]).
//! - [`Originals`]: the versions first opened, for undo, in a temp folder.
//!
//! No Tauri, no network, no clock, no watcher, no Trash: the host brings those. Depth: `DETAILS.md`.

mod files;
mod ids;
mod local_name;
mod originals;
mod platform;
mod session;
mod store;

pub use ids::{ContentHash, ContentHasher, LogEntryId, Millis, NotAnId, SessionId, Ticket};
pub use local_name::LocalName;
pub use originals::{Expired, Originals};
pub use session::{
    Action, ConflictAbout, ConflictAnswer, CopyTrouble, Effect, EndAnswer, EndHow, Event, NewSession, Notice,
    OpenAnswer, OriginalState, QuitAnswer, ReadAnswer, Refusal, ReloadAnswer, ReloadFrom, RemoteFile, ServerCheck,
    Session, Settings, Status, StopHow, UnsentReason, UploadAnswer, UploadSource, UploadTarget,
};
pub use store::{Found, OrphanReason, SessionStore};
