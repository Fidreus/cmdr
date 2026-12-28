//! What a file held that an import won't take, and reading its objects field by field so nothing in
//! it goes unnamed.

use serde::Serialize;
use serde::de::DeserializeOwned;
use serde_json::{Map, Value};

use super::wire::{SettingsSkipReason, SettingsSkippedItem};

/// How many skipped items are named. A file made to flood the dialog gets a count instead.
const MAX_NAMED: usize = 50;
/// How much of a name shows.
const MAX_NAME_CHARS: usize = 80;
/// The longest text any value may hold, themes and AI setups aside.
pub const MAX_TEXT: usize = 4096;
/// The most entries one list may hold: far past any real one.
pub const MAX_ENTRIES: usize = 1000;

/// Text from the file, fit to show: one line, no control characters, nothing that turns the reading
/// direction around, and cut to a length a dialog can hold.
pub fn shown(text: &str) -> String {
    let clean = |c: &char| {
        !c.is_control()
            && !matches!(*c, '\u{200b}'..='\u{200f}' | '\u{2028}'..='\u{202e}' | '\u{2060}'..='\u{2069}' | '\u{061c}' | '\u{feff}')
    };
    let mut chars = text.chars().filter(clean);
    let mut short: String = chars.by_ref().take(MAX_NAME_CHARS).collect();
    if chars.next().is_some() {
        short.push('…');
    }
    short
}

/// Everything skipped so far.
#[derive(Debug, Default)]
pub struct Skipped {
    pub items: Vec<SettingsSkippedItem>,
    pub more: u32,
}

impl Skipped {
    pub fn add(&mut self, name: &str, reason: SettingsSkipReason) {
        let item = SettingsSkippedItem {
            name: shown(name),
            reason,
        };
        if self.items.contains(&item) {
            return;
        }
        if self.items.len() < MAX_NAMED {
            self.items.push(item);
        } else {
            self.more = self.more.saturating_add(1);
        }
    }
}

/// One object of the file, read field by field. ❗ End every one with [`Fields::finish`]: what
/// nobody took by then is unknown, and gets named.
pub struct Fields<'a> {
    at: String,
    map: Map<String, Value>,
    skipped: &'a mut Skipped,
}

impl<'a> Fields<'a> {
    /// `value` as an object at `at` (`servers.sftp`), or `None`, named, when it isn't one.
    pub fn of(value: Value, at: &str, skipped: &'a mut Skipped) -> Option<Self> {
        match value {
            Value::Object(map) => Some(Self {
                at: at.to_string(),
                map,
                skipped,
            }),
            _ => {
                skipped.add(at, SettingsSkipReason::Invalid);
                None
            }
        }
    }

    /// Where this object names what it skips.
    pub fn skipped(&mut self) -> &mut Skipped {
        self.skipped
    }

    fn name(&self, key: &str) -> String {
        if self.at.is_empty() {
            key.to_string()
        } else {
            format!("{}.{key}", self.at)
        }
    }

    /// The value under `key`. `null` reads as absent.
    pub fn take(&mut self, key: &str) -> Option<Value> {
        self.map.remove(key).filter(|value| !value.is_null())
    }

    /// Names `key` as holding something that can't be right.
    pub fn invalid(&mut self, key: &str) {
        let name = self.name(key);
        self.skipped.add(&name, SettingsSkipReason::Invalid);
    }

    /// The text under `key`: one line, and no longer than any real one.
    pub fn text(&mut self, key: &str) -> Option<String> {
        match self.take(key)? {
            Value::String(text) if is_plain_text(&text) => Some(text),
            _ => {
                self.invalid(key);
                None
            }
        }
    }

    /// The switch under `key`, or `default`.
    pub fn switch(&mut self, key: &str, default: bool) -> bool {
        match self.take(key) {
            None => default,
            Some(Value::Bool(on)) => on,
            Some(_) => {
                self.invalid(key);
                default
            }
        }
    }

    /// The whole number under `key`, when it fits.
    pub fn number<N: TryFrom<u64>>(&mut self, key: &str) -> Option<N> {
        let value = self.take(key)?;
        let number = value.as_u64().and_then(|number| N::try_from(number).ok());
        if number.is_none() {
            self.invalid(key);
        }
        number
    }

    /// The list under `key`, at most [`MAX_ENTRIES`] long.
    pub fn list(&mut self, key: &str) -> Vec<Value> {
        match self.take(key) {
            None => Vec::new(),
            Some(Value::Array(list)) if list.len() <= MAX_ENTRIES => list,
            Some(_) => {
                self.invalid(key);
                Vec::new()
            }
        }
    }

    /// The value under `key` as a `T`, with the keys a `T` doesn't have named.
    pub fn typed<T: Serialize + DeserializeOwned>(&mut self, key: &str) -> Option<T> {
        let value = self.take(key)?;
        let name = self.name(key);
        typed(value, &name, self.skipped)
    }

    /// Names every key nobody took.
    pub fn finish(self) {
        for key in self.map.keys() {
            let name = self.name(key);
            self.skipped.add(&name, SettingsSkipReason::Unknown);
        }
    }
}

/// `value` as a `T`, or `None`, named, when it doesn't read as one. A key inside it that a `T` drops
/// is named as unknown.
pub fn typed<T: Serialize + DeserializeOwned>(value: Value, at: &str, skipped: &mut Skipped) -> Option<T> {
    let read = serde_json::from_value::<T>(value.clone())
        .ok()
        .filter(|_| texts_are_plain(&value));
    let Some(read) = read else {
        skipped.add(at, SettingsSkipReason::Invalid);
        return None;
    };
    if let Ok(kept) = serde_json::to_value(&read) {
        name_dropped(&value, &kept, at, skipped);
    }
    Some(read)
}

fn name_dropped(given: &Value, kept: &Value, at: &str, skipped: &mut Skipped) {
    let (Value::Object(given), Value::Object(kept)) = (given, kept) else {
        return;
    };
    for (key, value) in given {
        let name = format!("{at}.{key}");
        match kept.get(key) {
            Some(kept) => name_dropped(value, kept, &name, skipped),
            None if value.is_null() => {}
            None => skipped.add(&name, SettingsSkipReason::Unknown),
        }
    }
}

/// One line of a sane length.
pub fn is_plain_text(text: &str) -> bool {
    text.len() <= MAX_TEXT && !text.chars().any(char::is_control)
}

fn texts_are_plain(value: &Value) -> bool {
    match value {
        Value::String(text) => is_plain_text(text),
        Value::Array(list) => list.len() <= MAX_ENTRIES && list.iter().all(texts_are_plain),
        Value::Object(map) => map.values().all(texts_are_plain),
        _ => true,
    }
}
