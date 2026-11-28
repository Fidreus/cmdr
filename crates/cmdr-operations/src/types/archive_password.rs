//! The password a fresh archive is encrypted with, and the compress setting that
//! carries it in from the frontend.
//!
//! ❗ **Inbound only, memory only.** [`ArchivePassword`] derives neither `Debug`
//! nor `Serialize`: its `Debug` prints `<redacted>`, so a `{:?}` on anything
//! holding one stays safe to log, and nothing can put it in an event, the
//! journal, or a retry recipe. The engine's copy sits in a `Zeroizing` buffer
//! that is wiped when the last clone drops (the op settling, or a queued op
//! cancelled). Only that copy: the IPC request body and the webview's strings
//! are freed unwiped, which no Rust type here can reach.
//! It is shared (`Arc`) because a compress cut off by a dropped share runs its
//! producer again from the plan, and every run needs it.

use std::fmt;
use std::sync::Arc;

use serde::{Deserialize, Deserializer};
use zeroize::Zeroizing;

/// A non-empty archive password. ❌ Never logged, never serialized, never in
/// an event.
#[derive(Clone)]
pub struct ArchivePassword(Arc<Zeroizing<String>>);

impl ArchivePassword {
    /// Wraps `password`, or `None` when it is empty: an empty password would
    /// make an archive that only looks protected.
    pub fn new(password: String) -> Option<Self> {
        let password = Zeroizing::new(password);
        (!password.is_empty()).then(|| Self(Arc::new(password)))
    }

    /// The password text, for the writer that encrypts with it.
    pub fn expose(&self) -> &str {
        self.0.as_str()
    }
}

impl fmt::Debug for ArchivePassword {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("ArchivePassword(<redacted>)")
    }
}

impl<'de> Deserialize<'de> for ArchivePassword {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let text = String::deserialize(deserializer)?;
        Self::new(text).ok_or_else(|| serde::de::Error::custom("an archive password can't be empty"))
    }
}

/// On the wire it is a plain string.
impl specta::Type for ArchivePassword {
    fn definition(types: &mut specta::Types) -> specta::datatype::DataType {
        <String as specta::Type>::definition(types)
    }
}

/// How a fresh archive is encrypted. Absent means not encrypted.
#[derive(Debug, Clone, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
#[allow(
    missing_docs,
    reason = "a wire type: every `///` here reaches `bindings.ts` as JSDoc, so its fields stay as they ship"
)]
pub struct CompressEncryption {
    /// Encrypts every entry with WinZip AES-256. Never empty.
    pub password: ArchivePassword,
}

/// What a fresh compress writes with, beyond its sources and destination.
// DEFAULT-OK: no level is level six and no encryption is a plain archive, exactly
// what a compress without these settings writes; it claims nothing about a disk.
#[derive(Debug, Clone, Default)]
pub(crate) struct CompressSettings {
    /// Deflate level (1..=9); `None` is level six.
    pub(crate) level: Option<i64>,
    /// `None` writes an unencrypted archive.
    pub(crate) encryption: Option<CompressEncryption>,
}

impl CompressSettings {
    /// The password the producer encrypts with, if any.
    pub(crate) fn password(&self) -> Option<&ArchivePassword> {
        self.encryption.as_ref().map(|encryption| &encryption.password)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn debug_never_prints_the_password() {
        let settings = CompressSettings {
            level: Some(6),
            encryption: Some(CompressEncryption {
                password: ArchivePassword::new("test-secret-12345678".into()).expect("non-empty"),
            }),
        };
        let printed = format!("{settings:?}");
        assert!(!printed.contains("test-secret-12345678"), "{printed}");
        assert!(printed.contains("<redacted>"), "{printed}");
    }

    #[test]
    fn an_empty_password_is_refused() {
        assert!(ArchivePassword::new(String::new()).is_none());
        let parsed: Result<CompressEncryption, _> = serde_json::from_str(r#"{"password":""}"#);
        assert!(parsed.is_err());
    }

    #[test]
    fn the_wire_form_is_a_plain_string() {
        let parsed: CompressEncryption = serde_json::from_str(r#"{"password":"test-secret-1"}"#).expect("parses");
        assert_eq!(parsed.password.expose(), "test-secret-1");
    }
}
