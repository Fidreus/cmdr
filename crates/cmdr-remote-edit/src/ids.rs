//! The small typed values a session speaks in: ids, tickets, content hashes, and times.

use std::fmt;
use std::io::{self, Read};

use serde::{Deserialize, Serialize};

/// Text that can't be an id here: an id names a folder or a file, so it's 1 to 64 ASCII letters,
/// digits, and `-`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct NotAnId;

impl fmt::Display for NotAnId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("not an id: 1 to 64 ASCII letters, digits, and hyphens")
    }
}

impl std::error::Error for NotAnId {}

fn checked_id(text: String) -> Result<String, NotAnId> {
    let fits = (1..=64).contains(&text.len()) && text.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-');
    if fits { Ok(text) } else { Err(NotAnId) }
}

/// One editing session, and the name of its folder.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct SessionId(String);

/// The operation log entry a session writes to, which also keys the original it keeps. The host mints
/// it when the file is opened, before there's an entry, so the original needs no second name.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct LogEntryId(String);

impl SessionId {
    /// A new random id.
    pub fn fresh() -> Self {
        Self(uuid::Uuid::new_v4().to_string())
    }

    /// The id as text.
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl LogEntryId {
    /// The id as text.
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl TryFrom<String> for SessionId {
    type Error = NotAnId;
    fn try_from(text: String) -> Result<Self, NotAnId> {
        checked_id(text).map(Self)
    }
}

impl TryFrom<String> for LogEntryId {
    type Error = NotAnId;
    fn try_from(text: String) -> Result<Self, NotAnId> {
        checked_id(text).map(Self)
    }
}

impl From<SessionId> for String {
    fn from(id: SessionId) -> Self {
        id.0
    }
}

impl From<LogEntryId> for String {
    fn from(id: LogEntryId) -> Self {
        id.0
    }
}

/// One thing a session asked for (an upload, a read, a timer, …). Its answer carries the same ticket,
/// and a later ticket was always asked for later. Unique within one session and one run of the app.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Ticket(pub u64);

/// A time, in milliseconds since the Unix epoch. The host reads the clock.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub struct Millis(pub u64);

/// What a file holds, as its BLAKE3 hash.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct ContentHash(blake3::Hash);

impl ContentHash {
    /// Whether it's an empty file's.
    pub(crate) fn is_of_nothing(self) -> bool {
        self == Self::of(b"")
    }

    /// The BLAKE3 hash itself, for the engine that compares a file's bytes with it.
    pub fn as_blake3(&self) -> &[u8; 32] {
        self.0.as_bytes()
    }

    /// The hash of `bytes`.
    pub fn of(bytes: &[u8]) -> Self {
        Self(blake3::hash(bytes))
    }

    /// The hash of everything `reader` gives, and how many bytes that was. Blocking.
    pub fn of_reader(reader: impl Read) -> io::Result<(Self, u64)> {
        let mut hasher = blake3::Hasher::new();
        hasher.update_reader(reader)?;
        Ok((Self(hasher.finalize()), hasher.count()))
    }
}

/// The first characters only: enough to tell two apart in a test's output.
impl fmt::Debug for ContentHash {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "#{}", &self.0.to_hex()[..8])
    }
}

impl TryFrom<String> for ContentHash {
    type Error = blake3::HexError;
    fn try_from(text: String) -> Result<Self, Self::Error> {
        blake3::Hash::from_hex(text).map(Self)
    }
}

impl From<ContentHash> for String {
    fn from(hash: ContentHash) -> Self {
        hash.0.to_hex().to_string()
    }
}

/// Hashes bytes that come in pieces, a server's answer say.
#[derive(Debug, Clone)]
pub struct ContentHasher(blake3::Hasher);

impl ContentHasher {
    /// One that has seen nothing.
    #[allow(clippy::new_without_default, reason = "a default hasher says nothing `new` doesn't")]
    pub fn new() -> Self {
        Self(blake3::Hasher::new())
    }

    /// Takes the next piece.
    pub fn update(&mut self, bytes: &[u8]) {
        self.0.update(bytes);
    }

    /// The hash of everything so far, and how many bytes that was.
    pub fn finish(&self) -> (ContentHash, u64) {
        (ContentHash(self.0.finalize()), self.0.count())
    }
}
