//! The ONE place an attributes change's values become column text and back
//! (`operation_items.attrs_before` / `attrs_after`, schema v7; `DETAILS.md` § "An attributes
//! change restores the exact prior state").
//!
//! The text is JSON with explicit field names and named bits, so `sqlite3` reads it as is:
//! `{"mode":493,"flags":["locked"],"dos":["readOnly"]}`. ❗ The spelling is durable: a name
//! here is a schema fact, like a token in `types.rs`. Decoding is STRICT: an unknown field or
//! name, a missing field, a repeated name, or a mode outside `0o7777` reads as undecodable,
//! and the rollback skips that row (`Failed`), ❌ never a guess at what it meant.

use cmdr_fs::metadata::{AttributeValues, AttributesChange, DosAttributes, MODE_BITS, UserFlags};
use serde::{Deserialize, Serialize};

/// A user flag's durable name.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
enum FlagName {
    Hidden,
    Locked,
    AppendOnly,
    NoDump,
}

/// A DOS attribute's durable name.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
enum DosName {
    ReadOnly,
    Hidden,
    System,
    Archive,
}

const FLAGS: [(FlagName, UserFlags); 4] = [
    (FlagName::Hidden, UserFlags::HIDDEN),
    (FlagName::Locked, UserFlags::LOCKED),
    (FlagName::AppendOnly, UserFlags::APPEND_ONLY),
    (FlagName::NoDump, UserFlags::NO_DUMP),
];

const DOS: [(DosName, DosAttributes); 4] = [
    (DosName::ReadOnly, DosAttributes::READ_ONLY),
    (DosName::Hidden, DosAttributes::HIDDEN),
    (DosName::System, DosAttributes::SYSTEM),
    (DosName::Archive, DosAttributes::ARCHIVE),
];

/// The stored shape. Field order is the text's order.
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Stored {
    /// `deserialize_with` makes the field required: `null` is "no mode", a missing field is
    /// a damaged row.
    #[serde(deserialize_with = "Option::deserialize")]
    mode: Option<u32>,
    flags: Vec<FlagName>,
    dos: Vec<DosName>,
}

/// The column text for `values`.
pub(crate) fn encode(values: &AttributeValues) -> String {
    let stored = Stored {
        mode: values.mode,
        flags: FLAGS
            .iter()
            .filter(|(_, flag)| values.flags.contains(*flag))
            .map(|(name, _)| *name)
            .collect(),
        dos: DOS
            .iter()
            .filter(|(_, attribute)| values.dos.contains(*attribute))
            .map(|(name, _)| *name)
            .collect(),
    };
    serde_json::to_string(&stored).expect("a struct of a number and two name lists always serializes")
}

/// The values `text` records, or `None` when it isn't exactly what [`encode`] writes.
pub(crate) fn decode(text: &str) -> Option<AttributeValues> {
    let stored: Stored = serde_json::from_str(text).ok()?;
    if stored.mode.is_some_and(|mode| mode & !MODE_BITS != 0) {
        return None;
    }
    Some(AttributeValues {
        mode: stored.mode,
        flags: names_to_set(&stored.flags, &FLAGS, UserFlags::NONE)?,
        dos: names_to_set(&stored.dos, &DOS, DosAttributes::NONE)?,
    })
}

/// The set the names spell, or `None` for a repeated name.
fn names_to_set<N: PartialEq + Copy, S: Copy + std::ops::BitOr<Output = S>>(
    names: &[N],
    table: &[(N, S)],
    empty: S,
) -> Option<S> {
    let mut set = empty;
    for (index, name) in names.iter().enumerate() {
        if names[..index].contains(name) {
            return None;
        }
        let (_, bit) = table.iter().find(|(known, _)| known == name)?;
        set = set | *bit;
    }
    Some(set)
}

/// A row's change from its two columns. Both NULL is a row of another kind (`None`); one
/// NULL or a column that doesn't decode is a damaged row, also `None`, logged, so the
/// rollback skips it as `Failed` (a row with no values to compare is never acted on).
pub(crate) fn change_of_columns(seq: i64, before: Option<String>, after: Option<String>) -> Option<AttributesChange> {
    match (before, after) {
        (None, None) => None,
        (Some(before), Some(after)) => match (decode(&before), decode(&after)) {
            (Some(before), Some(after)) => Some(AttributesChange { before, after }),
            _ => {
                log::warn!(target: "operation_log", "row seq {seq}: attributes columns don't decode");
                None
            }
        },
        _ => {
            log::warn!(target: "operation_log", "row seq {seq}: only one attributes column is set");
            None
        }
    }
}

#[cfg(test)]
#[path = "attributes_codec_tests.rs"]
mod tests;
