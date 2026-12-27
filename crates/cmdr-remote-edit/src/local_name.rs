//! What a server's file is called on this disk.

use cmdr_fs::numbered_names::split_extension;
use cmdr_fs::validation::{HOST_NAME_LIMIT, NameRules, ValidationError, validate_filename};
use serde::{Deserialize, Serialize};

/// Room a cut name leaves for what editors put beside a file (`.name.swp`, `name~`, a temp name with
/// a random tail).
const ROOM_FOR_EDITORS: usize = 48;

/// The longest extension worth keeping when a name is cut. Past it, it's no extension an app is
/// picked by.
const LONGEST_EXTENSION: usize = 32;

/// The working copy's name: the server's own name wherever this disk takes it, else the nearest one
/// it does, with the extension kept so the same app and the same syntax colors apply.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct LocalName(String);

impl LocalName {
    /// The name on this computer's disk for a server file called `server_name`.
    pub fn of(server_name: &str) -> Self {
        Self::under(server_name, NameRules::posix(HOST_NAME_LIMIT).for_host_local_disk())
    }

    /// [`Self::of`] for a disk that follows `rules`.
    pub(crate) fn under(server_name: &str, rules: NameRules) -> Self {
        // `:` goes everywhere: Finder shows it as `/`, and Windows would open a stream with it.
        let mut name: String = server_name
            .chars()
            .map(|c| {
                if c == ':' || !takes(&format!("a{c}a"), rules) {
                    '_'
                } else {
                    c
                }
            })
            .collect();
        if !takes(&format!("a{}", trailing(&name)), rules) {
            name.truncate(name.trim_end_matches([' ', '.']).len());
        }
        if let Err(ValidationError::NameTooLong { .. }) = validate_filename(&name, rules) {
            name = cut(&name, rules);
        }
        if let Err(ValidationError::ReservedName { .. }) = validate_filename(&name, rules) {
            name.insert(0, '_');
        }
        if takes(&name, rules) {
            Self(name)
        } else {
            Self("file".to_string())
        }
    }

    /// The name as text.
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

/// A stored name is one path component, or it's no name of ours.
impl TryFrom<String> for LocalName {
    type Error = ValidationError;
    fn try_from(name: String) -> Result<Self, ValidationError> {
        validate_filename(&name, NameRules::posix(HOST_NAME_LIMIT).for_host_local_disk())?;
        Ok(Self(name))
    }
}

impl From<LocalName> for String {
    fn from(name: LocalName) -> Self {
        name.0
    }
}

fn takes(name: &str, rules: NameRules) -> bool {
    validate_filename(name, rules).is_ok()
}

fn trailing(name: &str) -> &str {
    &name[name.trim_end_matches([' ', '.']).len()..]
}

/// `name` shortened to what `rules` take, minus [`ROOM_FOR_EDITORS`], from the end of its stem.
fn cut(name: &str, rules: NameRules) -> String {
    let (stem, extension) = match split_extension(name) {
        (stem, Some(extension)) if extension.len() <= LONGEST_EXTENSION => (stem, Some(extension)),
        _ => (name, None),
    };
    let tail = extension.map(|extension| format!(".{extension}")).unwrap_or_default();
    let mut stem = stem.to_string();
    while !stem.is_empty() {
        let candidate = format!("{stem}{tail}");
        if takes(&format!("{candidate}{}", "a".repeat(ROOM_FOR_EDITORS)), rules) && takes(&candidate, rules) {
            return candidate;
        }
        stem.pop();
    }
    format!("file{tail}")
}

#[cfg(test)]
#[path = "local_name_test.rs"]
mod tests;
