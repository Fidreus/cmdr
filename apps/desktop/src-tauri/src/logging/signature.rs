//! [`ErrorSignature`]: which KIND of error an error line is, the same on every computer and in every
//! release until someone edits its words or its target.
//!
//! ❗ An automatic error report sends signatures in the clear, and a hash of something guessable can
//! be guessed back: hash a path, and anyone can test paths against it. So a signature is only ever
//! made of constants from Cmdr's public source, and each constructor is what makes sure of that:
//!
//! - [`ErrorSignature::of_template`] takes `&'static str`s, which `log_error!` fills from a string
//!   literal the compiler saw.
//! - [`ErrorSignature::of_panic`] takes a place in our own source tree, never an absolute path.
//! - [`ErrorSignature::of_frontend`] takes anything, and signs it only when it equals a string literal
//!   in the frontend's source (`error-templates.json`).
//!
//! ❌ Never add one that takes a plain `&str` and hashes it.

use std::collections::BTreeSet;
use std::fmt;

use serde::Deserialize;
use sha2::{Digest, Sha256};

/// Which kind of error: `e_` plus 10 hex characters.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub struct ErrorSignature([u8; 5]);

impl ErrorSignature {
    /// The signature of a line written in our Rust source: its log target and the format string as it
    /// stands there, `couldn't open {path}` and not the path.
    ///
    /// `None` for a template that opens with a placeholder (`{message}`, `{what} failed: {error}`). It
    /// leaves what broke to be filled in, so many different bugs would look like one kind.
    pub fn of_template(target: &'static str, template: &'static str) -> Option<Self> {
        names_a_kind(template).then(|| Self::hash(target, template))
    }

    /// The signature of a panic: the line in our source it came from. The line moves with edits above
    /// it, so a panic can get a new signature with a release.
    ///
    /// `None` outside our source tree. A dependency's place is an absolute path on the computer that
    /// built Cmdr, home folder and all.
    pub fn of_panic(target: &'static str, file: &str, line: u32) -> Option<Self> {
        let file = file.replace('\\', "/");
        let ours = ["apps/", "crates/"].iter().any(|root| file.starts_with(root));
        ours.then(|| Self::hash(target, &format!("{file}:{line}")))
    }

    /// The signature of a line the frontend sent. By the time it's here nothing tells a template from
    /// a sentence with a path in it (`log.error(`Couldn't open ${path}`)`), so both halves have to be
    /// in the list of literals from the frontend's source, which this binary holds.
    pub fn of_frontend(category: &str, template: &str) -> Option<Self> {
        let ours = FrontendLiterals::read();
        let (category, template) = (ours.categories.get(category)?, ours.templates.get(template)?);
        names_a_kind(template).then(|| Self::hash(&format!("FE:{category}"), template))
    }

    /// ❗ A change here gives every kind of error a new signature, and a new card with it. The pinned
    /// ones in `signature_tests.rs` say when that happens.
    fn hash(place: &str, template: &str) -> Self {
        let digest = Sha256::new()
            .chain_update(place)
            .chain_update([0])
            .chain_update(template)
            .finalize();
        let mut short = [0; 5];
        short.copy_from_slice(&digest[..5]);
        Self(short)
    }
}

impl fmt::Display for ErrorSignature {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("e_")?;
        self.0.iter().try_for_each(|byte| write!(f, "{byte:02x}"))
    }
}

impl fmt::Debug for ErrorSignature {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Display::fmt(self, f)
    }
}

/// Whether the source's own words open `template`, before any placeholder. `{{` and `}}` are braces it writes out.
fn names_a_kind(template: &str) -> bool {
    let mut rest = template.chars().peekable();
    while let Some(c) = rest.next() {
        match c {
            '{' if rest.next_if_eq(&'{').is_none() => return false,
            _ if c.is_alphanumeric() => return true,
            _ => {}
        }
    }
    false
}

/// The string literals of the frontend's error lines, and its log categories. `error-templates.test.ts`
/// reads them out of the source and fails when this file is behind it. A line missing here goes unsigned.
#[derive(Default, Deserialize)]
struct FrontendLiterals {
    categories: BTreeSet<String>,
    templates: BTreeSet<String>,
}

impl FrontendLiterals {
    /// Reads the few kilobytes anew each time: a frontend error is rare, and captures a backtrace anyway.
    fn read() -> Self {
        serde_json::from_str(include_str!("../../../src/lib/logging/error-templates.json")).unwrap_or_default()
    }
}

#[cfg(test)]
#[path = "signature_tests.rs"]
mod tests;
