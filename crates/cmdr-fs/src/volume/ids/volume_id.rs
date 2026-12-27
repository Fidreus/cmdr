//! [`VolumeId`]: a volume's identity as a type only the funnel can mint.

use std::borrow::Borrow;
use std::fmt;

use serde::{Serialize, Serializer};

/// Which volume a path, an index, a grant, or a registration belongs to.
///
/// Two disks sharing one id send deletes to the wrong one, so an id can't be built by hand.
/// It comes from one of two places:
///
/// - **minted** by a function in [`volume::ids`](super), the only code that reaches the
///   private constructor;
/// - **adopted** by [`VolumeId::from_wire`], for text that already IS an id.
///
/// ❌ No `From<String>`, `FromStr`, `Default`, or `Deserialize`: each is a way in that no
/// search finds. A stored struct opts its field in with [`stored_volume_id`]. ❌ No `Deref`
/// or `AsRef<str>`: an id would pass as any `&str`, a path included.
///
/// On the wire and in every store it's a plain string, and `bindings.ts` calls it `string`.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct VolumeId(String);

impl VolumeId {
    /// Wraps the text a funnel function assembled. Visible to `ids` alone.
    pub(super) fn minted(id: String) -> Self {
        Self(id)
    }

    /// An id that was minted before and comes back as text: an IPC argument, a store row, a
    /// setting. ❌ Never for text assembled here: that's a function in
    /// [`volume::ids`](super).
    pub fn from_wire(id: impl Into<String>) -> Self {
        Self(id.into())
    }

    /// The id as text, for a log line, a file name, the store, or the wire.
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

/// Lets a map keyed by `VolumeId` answer a lookup by `&str`. Sound because the id hashes and
/// compares exactly as its text does.
impl Borrow<str> for VolumeId {
    fn borrow(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for VolumeId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl Serialize for VolumeId {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(&self.0)
    }
}

/// Binds the id as its text. ❌ No `FromSql`: a row's id comes back through
/// [`from_wire`](VolumeId::from_wire), where a search finds it.
impl rusqlite::ToSql for VolumeId {
    fn to_sql(&self, assign: rusqlite::types::Assign) -> rusqlite::Result<()> {
        self.0.to_sql(assign)
    }
}

impl specta::Type for VolumeId {
    fn definition(types: &mut specta::Types) -> specta::datatype::DataType {
        <String as specta::Type>::definition(types)
    }
}

/// Reads a [`VolumeId`] back in a struct a store persists:
/// `#[serde(with = "cmdr_fs::volume::stored_volume_id")]` on the field. The stored form is
/// the plain string.
///
/// Spelled out per field because [`VolumeId`] has no `Deserialize` of its own.
pub mod stored_volume_id {
    use serde::{Deserialize, Deserializer, Serialize, Serializer};

    use super::VolumeId;

    /// Writes the id as its text.
    pub fn serialize<S: Serializer>(id: &VolumeId, serializer: S) -> Result<S::Ok, S::Error> {
        id.serialize(serializer)
    }

    /// Adopts the stored text ([`VolumeId::from_wire`]).
    pub fn deserialize<'de, D: Deserializer<'de>>(deserializer: D) -> Result<VolumeId, D::Error> {
        String::deserialize(deserializer).map(VolumeId::from_wire)
    }

    /// The same for an `Option<VolumeId>`: `#[serde(default, with = "…::stored_volume_id::option")]`.
    /// ❗ The `default` keeps an absent field reading as `None`, which serde does by itself for a
    /// plain `Option` and stops doing once a field names a codec.
    pub mod option {
        use serde::{Deserialize, Deserializer, Serialize, Serializer};

        use crate::volume::VolumeId;

        /// Writes the id as its text, or null.
        pub fn serialize<S: Serializer>(id: &Option<VolumeId>, serializer: S) -> Result<S::Ok, S::Error> {
            id.serialize(serializer)
        }

        /// Adopts the stored text, if there is one.
        pub fn deserialize<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Option<VolumeId>, D::Error> {
            Ok(Option::<String>::deserialize(deserializer)?.map(VolumeId::from_wire))
        }
    }

    /// The same for a map keyed by volume id.
    pub mod map {
        use std::collections::BTreeMap;

        use serde::{Deserialize, Deserializer, Serialize, Serializer};

        use crate::volume::VolumeId;

        /// Writes each key as its text.
        pub fn serialize<V: Serialize, S: Serializer>(
            map: &BTreeMap<VolumeId, V>,
            serializer: S,
        ) -> Result<S::Ok, S::Error> {
            map.serialize(serializer)
        }

        /// Adopts each key's stored text.
        pub fn deserialize<'de, V: Deserialize<'de>, D: Deserializer<'de>>(
            deserializer: D,
        ) -> Result<BTreeMap<VolumeId, V>, D::Error> {
            let map = BTreeMap::<String, V>::deserialize(deserializer)?;
            Ok(map
                .into_iter()
                .map(|(id, value)| (VolumeId::from_wire(id), value))
                .collect())
        }
    }

    /// The same for a `Vec<VolumeId>`.
    pub mod list {
        use serde::{Deserialize, Deserializer, Serialize, Serializer};

        use crate::volume::VolumeId;

        /// Writes each id as its text.
        pub fn serialize<S: Serializer>(ids: &[VolumeId], serializer: S) -> Result<S::Ok, S::Error> {
            ids.serialize(serializer)
        }

        /// Adopts each stored text.
        pub fn deserialize<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Vec<VolumeId>, D::Error> {
            let ids = Vec::<String>::deserialize(deserializer)?;
            Ok(ids.into_iter().map(VolumeId::from_wire).collect())
        }
    }
}

#[cfg(test)]
#[path = "volume_id_test.rs"]
mod volume_id_test;
