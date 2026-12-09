// The lint set this crate is held to lives in the workspace root's
// `[workspace.lints]`, opted into by `Cargo.toml`'s `lints.workspace = true`.
// `unused_crate_dependencies` can't go with them: it's judged per compilation
// unit, so it belongs on the lib alone. `missing_docs` and `unreachable_pub` are
// this crate's own contract, as in every crate whose surface is capped.
#![warn(unused_crate_dependencies)]
#![warn(unreachable_pub)]
#![deny(missing_docs)]

//! Everything about a custom theme that isn't I/O: THE key table (the one source the JSON
//! Schema, the starter file, the docs, the contrast checker, and the frontend derive
//! from), the strict color and font grammars, the TOML parser with line and column for
//! every problem, the `[light]` / `[dark]` / `extends` merge, completion (the house fill
//! and the contrast picks CSS can't make) into the payload every window applies, the
//! starter file, and the built-in themes. Pure and app-free; the app's `themes/` module
//! hosts it. Why it's shaped this way: `DETAILS.md`.

mod anchors;
mod builtin;
mod color;
mod complete;
mod contrast;
mod font;
mod keys;
mod parse;
mod payload;
mod position;
mod problem;
mod resolve;
mod starter;
mod suggest;

#[cfg(test)]
mod generated_tests;
#[cfg(test)]
mod parse_tests;

pub use builtin::BuiltInTheme;
pub use color::Rgba;
pub use font::{FontFamily, FontStack};
pub use keys::{HouseDefault, KeyGroup, THEME_KEYS, ThemeKey, ValueKind, theme_key};
pub use parse::{Appearance, KeyOutcome, KeyStatus, ParsedTheme, ThemeMetadata, ThemeValue, ThemeValues, parse_theme};
pub use payload::{ModePayload, ThemePayload};
pub use problem::{TextPosition, ThemeProblem, ThemeProblemKind, ThemeSection};
pub use resolve::ResolvedTheme;
pub use starter::starter_theme;
