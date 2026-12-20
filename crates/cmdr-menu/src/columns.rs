//! Full view's toggleable columns, as the menus see them: View > Columns' four checks and the
//! header popup's. The Rust twin of the frontend's `ToggleableColumn`
//! (`apps/desktop/src/lib/file-explorer/views/full-list-column-model.ts`), which owns the column
//! registry itself; the menus only need the four words, their rows, and a set of them.

use serde::{Deserialize, Serialize};

use crate::ids::{COLUMN_ATTRIBUTES_ID, COLUMN_DATE_ID, COLUMN_SIZE_ID, COLUMN_TAGS_ID};

/// A Full-view column the user shows or hides. Wire words are the frontend's (`"tags"`, …).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub enum FullColumn {
    Tags,
    Size,
    Date,
    Attributes,
}

impl FullColumn {
    /// Menu order: View > Columns' rows and the header popup's, top to bottom.
    pub const ALL: [Self; 4] = [Self::Tags, Self::Size, Self::Date, Self::Attributes];

    /// The View > Columns row's id.
    pub const fn menu_id(self) -> &'static str {
        match self {
            Self::Tags => COLUMN_TAGS_ID,
            Self::Size => COLUMN_SIZE_ID,
            Self::Date => COLUMN_DATE_ID,
            Self::Attributes => COLUMN_ATTRIBUTES_ID,
        }
    }

    /// The row's label key, the same in View > Columns and the header popup.
    pub const fn label_key(self) -> &'static str {
        match self {
            Self::Tags => "menu.view.column.tags",
            Self::Size => "menu.view.column.size",
            Self::Date => "menu.view.column.date",
            Self::Attributes => "menu.view.column.attributes",
        }
    }

    /// The column's word in an id or a log line, the same as its wire word.
    pub const fn word(self) -> &'static str {
        match self {
            Self::Tags => "tags",
            Self::Size => "size",
            Self::Date => "date",
            Self::Attributes => "attributes",
        }
    }

    const fn bit(self) -> u8 {
        1 << self as u8
    }
}

/// Which toggleable columns a tab shows, as a bitset a host can keep in an `AtomicU8`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FullColumnSet(u8);

impl FullColumnSet {
    /// Size and Date: what a tab shows until its user toggles a column, and what the frontend's
    /// `DEFAULT_VISIBLE` holds.
    pub const DEFAULT: Self = Self(FullColumn::Size.bit() | FullColumn::Date.bit());

    pub const fn contains(self, column: FullColumn) -> bool {
        self.0 & column.bit() != 0
    }

    /// The raw bits, for an `AtomicU8`.
    pub const fn bits(self) -> u8 {
        self.0
    }

    /// The set the bits from [`Self::bits`] stand for; bits no column owns drop.
    pub const fn from_bits(bits: u8) -> Self {
        let all =
            FullColumn::Tags.bit() | FullColumn::Size.bit() | FullColumn::Date.bit() | FullColumn::Attributes.bit();
        Self(bits & all)
    }
}

/// On the wire, the set is the frontend's array of column words, in menu order
/// (`serializeVisibleColumns`); a field holding one names `Vec<FullColumn>` as its specta type.
impl Serialize for FullColumnSet {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.collect_seq(FullColumn::ALL.into_iter().filter(|&column| self.contains(column)))
    }
}

impl<'de> Deserialize<'de> for FullColumnSet {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        Ok(Vec::<FullColumn>::deserialize(deserializer)?.into_iter().collect())
    }
}

impl FromIterator<FullColumn> for FullColumnSet {
    fn from_iter<I: IntoIterator<Item = FullColumn>>(columns: I) -> Self {
        Self(columns.into_iter().fold(0, |bits, column| bits | column.bit()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_wire_words_are_the_frontends() {
        for column in FullColumn::ALL {
            let wire = serde_json::to_string(&column).unwrap();
            assert_eq!(wire, format!("\"{}\"", column.word()));
            assert_eq!(serde_json::from_str::<FullColumn>(&wire).unwrap(), column);
        }
    }

    #[test]
    fn the_default_is_size_and_date() {
        let shown: Vec<_> = FullColumn::ALL
            .into_iter()
            .filter(|&c| FullColumnSet::DEFAULT.contains(c))
            .collect();
        assert_eq!(shown, [FullColumn::Size, FullColumn::Date]);
    }

    #[test]
    fn a_set_round_trips_through_its_bits() {
        let set: FullColumnSet = [FullColumn::Tags, FullColumn::Attributes].into_iter().collect();
        assert_eq!(FullColumnSet::from_bits(set.bits()), set);
        assert!(set.contains(FullColumn::Tags) && !set.contains(FullColumn::Size));
        assert_eq!(FullColumnSet::from_bits(0xFF), FullColumn::ALL.into_iter().collect());
    }

    #[test]
    fn a_set_crosses_the_wire_as_the_frontends_array_in_menu_order() {
        let set: FullColumnSet = serde_json::from_str(r#"["attributes","tags"]"#).unwrap();
        assert_eq!(serde_json::to_string(&set).unwrap(), r#"["tags","attributes"]"#);
    }
}
