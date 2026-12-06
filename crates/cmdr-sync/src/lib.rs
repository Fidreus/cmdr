// The lint set this crate is held to lives in the workspace root's
// `[workspace.lints]`, opted into by `Cargo.toml`'s `lints.workspace = true`.
// `unused_crate_dependencies` can't go with them: it's judged per compilation
// unit, so it belongs on the lib alone. `missing_docs` and `unreachable_pub` are
// this crate's own contract, as in every crate whose surface is capped.
#![warn(unused_crate_dependencies)]
#![warn(unreachable_pub)]
#![deny(missing_docs)]

//! Synchronize folders (⌘S): compare two folder trees on any two volumes, plan an
//! action per pair, check the plan, and keep the user's saved profiles. Tauri-free.
//!
//! The pure half (`model`, `classify`, `plan`, `guards`, `profiles`, `view`) builds for the
//! browser too, since ⇧F2 in `cmdr-listing` classifies through it. The host half
//! (`walk`, `content`) reads volumes and is gated on `cmdr_host`. The write half
//! is `cmdr-operations`' compound `Sync` operation. See `DETAILS.md`.

pub mod classify;
#[cfg(cmdr_host)]
pub mod content;
pub mod guards;
pub mod model;
pub mod plan;
pub mod profiles;
pub mod view;
#[cfg(cmdr_host)]
pub mod walk;

#[cfg(test)]
mod classify_test;
#[cfg(test)]
mod guards_test;
#[cfg(test)]
mod model_test;
#[cfg(test)]
mod plan_proptest;
#[cfg(test)]
mod plan_switch_test;
#[cfg(test)]
mod plan_test;
#[cfg(test)]
mod profiles_test;
#[cfg(test)]
mod test_trees;
#[cfg(all(test, cmdr_host))]
mod test_volume;
#[cfg(test)]
mod view_test;
