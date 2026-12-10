//! The `theme.active` setting: what it may hold, and how Rust reads it. `"cmdr"` is the house
//! look, a built-in id is that built-in, and `"file:<name>.toml"` is a file in the themes folder,
//! named bare (no folder, no `..`). Read from `settings.json` through the managed policy's
//! overlay, so an organization's pin wins over what the person stored.

use cmdr_theme::BuiltInTheme;

use crate::managed_policy::{ManagedPolicy, locked_settings, overlay};

/// The settings-registry id.
pub const SETTING_ID: &str = "theme.active";
/// The value that selects the house look (and the setting's default).
pub const HOUSE: &str = "cmdr";
/// The prefix of a value that selects a file in the themes folder.
pub const FILE_PREFIX: &str = "file:";

/// What `theme.active` selects.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Selection {
    /// The house look: no theme.
    House,
    /// A built-in theme.
    BuiltIn(BuiltInTheme),
    /// A value that's neither the house look, a built-in id, nor a file: a built-in this build
    /// doesn't have (a newer one, synced from another Mac) or a hand-edited typo.
    UnknownBuiltIn(String),
    /// A theme file, by its bare name.
    File(String),
    /// `file:` with a name that can't name a file in the themes folder: empty, a separator, `.`
    /// or `..`, a colon (a Windows drive or stream), or not `.toml`.
    BadFileName(String),
}

impl Selection {
    /// Reads a stored value. Never fails: every value means something.
    pub fn parse(value: &str) -> Self {
        if value == HOUSE {
            return Self::House;
        }
        if let Some(name) = value.strip_prefix(FILE_PREFIX) {
            return if is_bare_theme_file_name(name) {
                Self::File(name.to_owned())
            } else {
                Self::BadFileName(name.to_owned())
            };
        }
        match BuiltInTheme::from_id(value) {
            Some(theme) => Self::BuiltIn(theme),
            None => Self::UnknownBuiltIn(value.to_owned()),
        }
    }
}

/// The `theme.active` value that selects the file `name`.
pub fn file_value(name: &str) -> String {
    format!("{FILE_PREFIX}{name}")
}

/// Whether `name` is a bare `*.toml` file name: one path component, nothing a path could climb
/// or jump through. The extension compares case-insensitively (`Blue.TOML` is a theme).
pub fn is_bare_theme_file_name(name: &str) -> bool {
    let bare = !name.is_empty() && name != "." && name != ".." && !name.contains(['/', '\\', ':', '\0']);
    bare && has_toml_extension(name)
}

/// Whether `name` ends in `.toml`, case-insensitively, with something before it.
pub fn has_toml_extension(name: &str) -> bool {
    let Some(stem_len) = name.len().checked_sub(".toml".len()) else {
        return false;
    };
    stem_len > 0
        && name
            .get(stem_len..)
            .is_some_and(|extension| extension.eq_ignore_ascii_case(".toml"))
}

/// The `theme.active` value in `settings_json` (the file's text, if it read), as the organization's
/// policy leaves it. A missing file, key, or non-string value reads as the house look.
pub fn stored_value(settings_json: Option<&str>, policy: &ManagedPolicy) -> String {
    let mut settings = settings_json
        .and_then(|text| serde_json::from_str(text).ok())
        .unwrap_or(serde_json::Value::Null);
    overlay(policy, &mut settings);
    settings
        .get(SETTING_ID)
        .and_then(serde_json::Value::as_str)
        .unwrap_or(HOUSE)
        .to_owned()
}

/// Which of the settings a theme can also set an organization's policy pins. The policy wins
/// over the theme's `accent` and forcing `appearance`.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct PolicyPins {
    /// `appearance.appColor` is locked.
    pub app_color: bool,
    /// `theme.mode` is locked.
    pub mode: bool,
}

impl PolicyPins {
    /// The pins `policy` holds, by the settings ids it locks (`managed_policy::locked_settings`).
    pub fn of(policy: &ManagedPolicy) -> Self {
        Self::from_locked_ids(locked_settings(policy).iter().map(|locked| locked.id.as_str()))
    }

    /// The pins among a list of locked setting ids.
    pub fn from_locked_ids<'a>(mut ids: impl Iterator<Item = &'a str> + Clone) -> Self {
        Self {
            app_color: ids.clone().any(|id| id == "appearance.appColor"),
            mode: ids.any(|id| id == "theme.mode"),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn values_parse_to_what_they_select() {
        assert_eq!(Selection::parse("cmdr"), Selection::House);
        assert_eq!(
            Selection::parse("retro-blue"),
            Selection::BuiltIn(BuiltInTheme::RetroBlue)
        );
        assert_eq!(
            Selection::parse("classic-gray"),
            Selection::BuiltIn(BuiltInTheme::ClassicGray)
        );
        assert_eq!(
            Selection::parse("neon-pink"),
            Selection::UnknownBuiltIn("neon-pink".into())
        );
        assert_eq!(Selection::parse(""), Selection::UnknownBuiltIn(String::new()));
        assert_eq!(Selection::parse("file:blue.toml"), Selection::File("blue.toml".into()));
        assert_eq!(
            Selection::parse("file:My Theme.TOML"),
            Selection::File("My Theme.TOML".into())
        );
        assert_eq!(Selection::parse("file:a..b.toml"), Selection::File("a..b.toml".into()));
    }

    #[test]
    fn a_file_value_names_one_toml_file_and_nothing_a_path_could_climb_through() {
        for bad in [
            "",
            ".toml",
            "..",
            ".",
            "../evil.toml",
            "sub/blue.toml",
            "sub\\blue.toml",
            "C:blue.toml",
            "blue.toml:stream",
            "nul\0.toml",
            "blue.txt",
            "blue",
            "blue.toml.bak",
        ] {
            assert_eq!(
                Selection::parse(&file_value(bad)),
                Selection::BadFileName(bad.into()),
                "{bad:?}"
            );
        }
    }

    #[test]
    fn the_setting_reads_through_the_policy_and_falls_back_to_the_house_look() {
        let none = ManagedPolicy::default();
        assert_eq!(
            stored_value(Some(r#"{"theme.active":"retro-blue"}"#), &none),
            "retro-blue"
        );
        assert_eq!(stored_value(Some(r#"{"theme.active":5}"#), &none), HOUSE);
        assert_eq!(stored_value(Some("not json"), &none), HOUSE);
        assert_eq!(stored_value(None, &none), HOUSE);
        assert_eq!(stored_value(Some("{}"), &none), HOUSE);
    }

    #[test]
    fn pins_follow_the_locked_setting_ids() {
        assert_eq!(PolicyPins::of(&ManagedPolicy::default()), PolicyPins::default());
        let both = PolicyPins::from_locked_ids(["analytics.enabled", "theme.mode", "appearance.appColor"].into_iter());
        assert_eq!(
            both,
            PolicyPins {
                app_color: true,
                mode: true
            }
        );
        let mode = PolicyPins::from_locked_ids(["theme.mode"].into_iter());
        assert_eq!(
            mode,
            PolicyPins {
                app_color: false,
                mode: true
            }
        );
    }
}
