//! [`ErrorSignatures`]: which kinds of error an automatic report is about, as its manifest names them.

use serde::{Deserialize, Serialize};

use crate::logging::ErrorSignature;

/// Kinds of error one report tells apart. The api server reads no more (`src/error-signatures.ts` there).
const MAX_KINDS: usize = 20;

/// The errors of one report by kind, in the order each kind first came.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct ErrorSignatures {
    pub entries: Vec<SignatureCount>,
    /// Errors without a signature, and those of a kind past the first [`MAX_KINDS`]. The server takes
    /// them as possibly new, so they get the report through.
    pub unsigned: u32,
}

/// How often one kind of error came.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct SignatureCount {
    /// `e_` plus 10 hex characters.
    pub signature: String,
    pub count: u32,
}

impl ErrorSignatures {
    /// Counts one more error.
    pub fn add(&mut self, signature: Option<ErrorSignature>) {
        let Some(signature) = signature.map(|signature| signature.to_string()) else {
            self.unsigned = self.unsigned.saturating_add(1);
            return;
        };
        if let Some(known) = self.entries.iter_mut().find(|entry| entry.signature == signature) {
            known.count = known.count.saturating_add(1);
        } else if self.entries.len() < MAX_KINDS {
            self.entries.push(SignatureCount { signature, count: 1 });
        } else {
            self.unsigned = self.unsigned.saturating_add(1);
        }
    }
}
