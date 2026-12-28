//! Reading a file someone picked as a settings file, trusting nothing about it: a size limit checked
//! before and during the read, a regular file only, and JSON with no key twice and little nesting.

use std::cell::Cell;
use std::fs::OpenOptions;
use std::io::Read;
use std::path::Path;

use serde::de::{DeserializeSeed, Deserializer, MapAccess, SeqAccess, Visitor};
use serde_json::{Map, Value};

use super::wire::SettingsFileError;

/// The largest settings file read or written. A full one is a few kB plus its themes.
pub const MAX_BYTES: u32 = 2_000_000;

/// How deep the JSON may nest. The deepest real value, a preset's options, is six.
const MAX_DEPTH: usize = 12;

/// The bytes of the file at `path`. Blocking, and a dead mount can hold it: call it with a deadline.
///
/// `O_NONBLOCK` keeps the open from waiting on a pipe nobody writes to, and the kind is asked of the
/// opened handle, so nothing can swap the file between the check and the read.
pub fn read_bounded(path: &Path) -> Result<Vec<u8>, SettingsFileError> {
    let mut options = OpenOptions::new();
    options.read(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::custom_flags(&mut options, libc::O_NONBLOCK);
    // Windows refuses to open a folder at all, so the kind comes from the path when the open didn't work.
    let file = options.open(path).map_err(|_| {
        if path.is_dir() {
            SettingsFileError::NotAFile
        } else {
            SettingsFileError::Unreadable
        }
    })?;
    let metadata = file.metadata().map_err(|_| SettingsFileError::Unreadable)?;
    if !metadata.is_file() {
        return Err(SettingsFileError::NotAFile);
    }
    let too_large = SettingsFileError::TooLarge { max_bytes: MAX_BYTES };
    if metadata.len() > u64::from(MAX_BYTES) {
        return Err(too_large);
    }
    let mut bytes = Vec::new();
    file.take(u64::from(MAX_BYTES) + 1)
        .read_to_end(&mut bytes)
        .map_err(|_| SettingsFileError::Unreadable)?;
    if bytes.len() > MAX_BYTES as usize {
        return Err(too_large);
    }
    Ok(bytes)
}

/// `bytes` as one JSON object. Refuses what isn't JSON, a key that appears twice in one object (two
/// readers could each pick another one), and nesting past [`MAX_DEPTH`]. A leading byte order mark,
/// which Windows editors write, is fine.
pub fn parse(bytes: &[u8]) -> Result<Map<String, Value>, SettingsFileError> {
    let bytes = bytes.strip_prefix(b"\xef\xbb\xbf").unwrap_or(bytes);
    let refused = Cell::new(false);
    let mut reader = serde_json::Deserializer::from_slice(bytes);
    let value = Strict {
        depth_left: MAX_DEPTH,
        refused: &refused,
    }
    .deserialize(&mut reader)
    .and_then(|value| reader.end().map(|()| value));
    match value {
        Ok(Value::Object(map)) => Ok(map),
        Err(_) if refused.get() => Err(SettingsFileError::Malformed),
        Ok(_) | Err(_) => Err(SettingsFileError::NotASettingsFile),
    }
}

/// One value, at most `depth_left` levels deep.
#[derive(Clone, Copy)]
struct Strict<'a> {
    depth_left: usize,
    /// Set when the text was JSON and broke one of our own rules.
    refused: &'a Cell<bool>,
}

impl Strict<'_> {
    fn deeper<E: serde::de::Error>(self) -> Result<Self, E> {
        match self.depth_left.checked_sub(1) {
            Some(depth_left) => Ok(Self { depth_left, ..self }),
            None => Err(self.refuse("nested too deep")),
        }
    }

    fn refuse<E: serde::de::Error>(self, why: &str) -> E {
        self.refused.set(true);
        E::custom(why)
    }
}

impl<'de> DeserializeSeed<'de> for Strict<'_> {
    type Value = Value;

    fn deserialize<D: Deserializer<'de>>(self, deserializer: D) -> Result<Value, D::Error> {
        deserializer.deserialize_any(self)
    }
}

impl<'de> Visitor<'de> for Strict<'_> {
    type Value = Value;

    fn expecting(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str("a JSON value")
    }

    fn visit_bool<E>(self, value: bool) -> Result<Value, E> {
        Ok(Value::Bool(value))
    }

    fn visit_i64<E>(self, value: i64) -> Result<Value, E> {
        Ok(Value::from(value))
    }

    fn visit_u64<E>(self, value: u64) -> Result<Value, E> {
        Ok(Value::from(value))
    }

    fn visit_f64<E>(self, value: f64) -> Result<Value, E> {
        Ok(Value::from(value))
    }

    fn visit_str<E>(self, value: &str) -> Result<Value, E> {
        Ok(Value::from(value))
    }

    fn visit_string<E>(self, value: String) -> Result<Value, E> {
        Ok(Value::String(value))
    }

    fn visit_unit<E>(self) -> Result<Value, E> {
        Ok(Value::Null)
    }

    fn visit_seq<A: SeqAccess<'de>>(self, mut items: A) -> Result<Value, A::Error> {
        let inner = self.deeper()?;
        let mut list = Vec::new();
        while let Some(item) = items.next_element_seed(inner)? {
            list.push(item);
        }
        Ok(Value::Array(list))
    }

    fn visit_map<A: MapAccess<'de>>(self, mut entries: A) -> Result<Value, A::Error> {
        let inner = self.deeper()?;
        let mut map = Map::new();
        while let Some(key) = entries.next_key::<String>()? {
            if map.contains_key(&key) {
                return Err(self.refuse("a key twice"));
            }
            let value = entries.next_value_seed(inner)?;
            map.insert(key, value);
        }
        Ok(Value::Object(map))
    }
}

#[cfg(test)]
#[path = "strict_json_tests.rs"]
mod tests;
