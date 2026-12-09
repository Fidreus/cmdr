//! The built-in themes, shipped as TOML in `themes/` and parsed by the same parser as a
//! user's file (`parse_theme(theme.source())`). Each is a starting point users copy or
//! `extends`, so a built-in never extends anything itself (no chains). A leaf module: the
//! parser names `BuiltInTheme` for `extends`, so this one never names the parser.

/// A theme that ships with the app. On the wire by its id (`retro-blue`), so the frontend can
/// name each one in the user's language (its TOML `name` is English).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize, specta::Type)]
#[serde(rename_all = "kebab-case")]
pub enum BuiltInTheme {
    /// Blue panels and cyan text (`retro-blue`).
    RetroBlue,
    /// White panes in gray chrome with a navy cursor bar (`classic-gray`).
    ClassicGray,
}

impl BuiltInTheme {
    /// Every built-in, in the order the theme list shows them.
    pub const ALL: [Self; 2] = [Self::RetroBlue, Self::ClassicGray];

    /// The id `extends` and the `theme.active` setting name it by.
    pub const fn id(self) -> &'static str {
        match self {
            Self::RetroBlue => "retro-blue",
            Self::ClassicGray => "classic-gray",
        }
    }

    /// The built-in an id names, if any. Exact match: ids are lowercase kebab-case.
    pub fn from_id(id: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|theme| theme.id() == id)
    }

    /// The theme's TOML source, as a user would see it in a copy.
    pub const fn source(self) -> &'static str {
        match self {
            Self::RetroBlue => include_str!("../themes/retro-blue.toml"),
            Self::ClassicGray => include_str!("../themes/classic-gray.toml"),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ids_round_trip() {
        for theme in BuiltInTheme::ALL {
            assert_eq!(BuiltInTheme::from_id(theme.id()), Some(theme));
        }
        assert_eq!(BuiltInTheme::from_id("Retro-Blue"), None);
        assert_eq!(BuiltInTheme::from_id("cmdr"), None);
    }

    #[test]
    fn the_wire_names_each_by_its_id() {
        for theme in BuiltInTheme::ALL {
            let wire = serde_json::to_string(&theme).expect("a unit variant serializes");
            assert_eq!(wire, format!("\"{}\"", theme.id()));
        }
    }

    #[test]
    fn built_ins_carry_the_schema_line_first() {
        for theme in BuiltInTheme::ALL {
            assert!(
                theme
                    .source()
                    .starts_with("#:schema https://getcmdr.com/theme.schema.json\n"),
                "{}",
                theme.id()
            );
        }
    }
}
