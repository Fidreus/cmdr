//! Everything that can be wrong with a theme, as ONE closed enum. No variant carries a
//! sentence: the frontend words each one through `t()` from its data. Strings in the data
//! (`key`, `value`, `id`, `new_name`) come from the user's file or folder verbatim, so
//! they're text to render as text, never markup.

use serde::{Deserialize, Serialize};

use crate::keys::ValueKind;

/// Where in the file a problem points: 1-based line and column, the column counted in
/// characters (not bytes), so a key after an emoji comment doesn't drift.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize, specta::Type)]
pub struct TextPosition {
    /// 1-based line.
    pub line: u32,
    /// 1-based column, in characters.
    pub column: u32,
}

/// Which part of a theme file a key sits in. `Theme`-prefixed because the app's `bindings.ts` is
/// one flat namespace that already holds `cmdr-about`'s `Section` (specta names a type by its
/// Rust ident; a serde container rename doesn't reach the export).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub enum ThemeSection {
    /// The top level: applies to both modes.
    Top,
    /// `[light]`.
    Light,
    /// `[dark]`.
    Dark,
}

/// One problem with a theme, and where it is when it has a place in the file.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
pub struct ThemeProblem {
    /// Where it points. `None` for whole-file problems the host reports.
    pub at: Option<TextPosition>,
    /// What's wrong.
    pub kind: ThemeProblemKind,
}

/// What's wrong. The parser emits the first group; the host (reading, watching, listing
/// the themes folder) emits the rest. Closed: a new variant is a wire change.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(tag = "type", rename_all = "camelCase", rename_all_fields = "camelCase")]
pub enum ThemeProblemKind {
    // ── Parse-level: the position points at the key or value ──
    /// The file isn't valid TOML here (an unclosed string, a duplicate key, …). Points at
    /// the spot the TOML parser gave up on.
    SyntaxProblem,
    /// No such key. Points at the key. `suggestion` is the nearest real key valid in the
    /// same section (edit distance ≤ 2, or a prefix), if any.
    UnknownKey {
        /// The key as written.
        key: String,
        /// The key the user probably meant.
        suggestion: Option<String>,
    },
    /// The value isn't a color the grammar takes. Points at the value.
    BadColor {
        /// The key.
        key: String,
        /// The value as written.
        value: String,
    },
    /// A translucent color where only an opaque one works (`background`). Points at the
    /// value.
    MustBeOpaque {
        /// The key.
        key: String,
    },
    /// The value isn't a font stack the grammar takes. Points at the value.
    BadFontStack {
        /// The key.
        key: String,
        /// The value as written.
        value: String,
    },
    /// A number outside the key's range. Points at the value.
    OutOfRange {
        /// The key.
        key: String,
        /// Smallest allowed.
        min: u16,
        /// Largest allowed.
        max: u16,
    },
    /// The value has the wrong type for its key (`name = 5`, `appearance = "blue"`, a
    /// table where a value goes). Points at the value.
    BadValue {
        /// The key.
        key: String,
        /// What the key takes.
        expected: ValueKind,
    },
    /// A key that may only appear at the top level (fonts, metadata, or a nested section)
    /// inside `[light]` / `[dark]`. Points at the key.
    NotAllowedInSection {
        /// The key.
        key: String,
        /// The section it's in.
        section: ThemeSection,
    },
    /// `extends` (or the selected theme) names a built-in theme that doesn't exist.
    UnknownBuiltIn {
        /// The id as written.
        id: String,
    },
    /// A `file-type-*` key: reserved for per-type row colors, checked but not applied
    /// yet. Informational. Points at the key.
    ReservedKey {
        /// The key.
        key: String,
    },
    /// More problems than one list shows; the rest are left out.
    TooManyProblems {
        /// How many were left out.
        omitted: u32,
    },

    // ── File-level: the host emits these, with no position ──
    /// The selected file is empty.
    EmptyFile,
    /// The selected file is bigger than a theme can be.
    TooLarge {
        /// The cap, in bytes.
        #[serde(rename = "maxBytes")]
        max_bytes: u32,
    },
    /// The selected file isn't UTF-8 text.
    NotText,
    /// The selected name isn't a regular file (a folder, a device, …).
    NotAFile,
    /// The selected file exists but can't be read (permissions, a lock).
    Unreadable,
    /// The selected file went away while it was in use.
    FileMissing,
    /// The selected file was renamed; the theme doesn't follow it.
    FileRenamed {
        /// The name it has now.
        #[serde(rename = "newName")]
        new_name: String,
    },
    /// The selected file wasn't there when the app started.
    MissingAtStartup,
    /// The themes folder doesn't exist.
    FolderMissing,
    /// The themes folder holds more theme files than the list shows.
    TooManyFiles {
        /// How many the list shows.
        #[serde(rename = "maxFiles")]
        max_files: u32,
    },
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_wire_shape_is_tagged_camel_case_data() {
        let problem = ThemeProblem {
            at: Some(TextPosition { line: 12, column: 5 }),
            kind: ThemeProblemKind::UnknownKey {
                key: "text-mute".to_owned(),
                suggestion: Some("text-muted".to_owned()),
            },
        };
        assert_eq!(
            serde_json::to_string(&problem).expect("serializes"),
            r#"{"at":{"line":12,"column":5},"kind":{"type":"unknownKey","key":"text-mute","suggestion":"text-muted"}}"#
        );
        let renamed = ThemeProblem {
            at: None,
            kind: ThemeProblemKind::FileRenamed {
                new_name: "blue.toml".to_owned(),
            },
        };
        assert_eq!(
            serde_json::to_string(&renamed).expect("serializes"),
            r#"{"at":null,"kind":{"type":"fileRenamed","newName":"blue.toml"}}"#
        );
        let unit = serde_json::to_string(&ThemeProblemKind::EmptyFile).expect("serializes");
        assert_eq!(unit, r#"{"type":"emptyFile"}"#);
        let expected = serde_json::to_string(&ThemeProblemKind::BadValue {
            key: "name".to_owned(),
            expected: ValueKind::OpaqueColor,
        })
        .expect("serializes");
        assert_eq!(expected, r#"{"type":"badValue","key":"name","expected":"opaqueColor"}"#);
    }
}
