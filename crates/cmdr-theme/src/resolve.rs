//! The merge: a parsed file's layers, flattened into one set of values per mode.
//!
//! Precedence, lowest first: the `extends` built-in (already flattened), the file's top
//! level, then the file's `[light]` / `[dark]`. Fonts and metadata are top level only.
//! Keys that failed aren't in the layers, so they're simply absent here; the host fills
//! them from the last good theme.

use std::fmt::Write as _;

use crate::builtin::BuiltInTheme;
use crate::keys::{KeyGroup, theme_key};
use crate::parse::{Appearance, ParsedTheme, ThemeValue, ThemeValues, parse_theme};

/// A theme flattened per mode, before completion fills in what it left out.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ResolvedTheme {
    /// `name`, if the file set one (never inherited).
    pub name: Option<String>,
    /// `description`, if the file set one (never inherited).
    pub description: Option<String>,
    /// `author`, if the file set one (never inherited).
    pub author: Option<String>,
    /// The file's `appearance`, else the extended built-in's, else `System`.
    pub appearance: Appearance,
    /// The built-in it started from.
    pub extends: Option<BuiltInTheme>,
    /// Light mode's colors; `None` when the theme has no light payload (the house look
    /// shows in light mode).
    pub light: Option<ThemeValues>,
    /// Dark mode's colors; `None` when the theme has no dark payload.
    pub dark: Option<ThemeValues>,
    /// The font keys, shared by both modes.
    pub fonts: ThemeValues,
}

/// Flattens the layers, `extends` included. A `From` on this side (not a method on
/// `ParsedTheme`) keeps `parse` from depending back on the merge.
impl From<&ParsedTheme> for ResolvedTheme {
    fn from(theme: &ParsedTheme) -> Self {
        // A built-in never extends, so this is one level deep at most.
        let base = theme
            .metadata
            .extends
            .map(|built_in| flatten(&parse_theme(built_in.source()), None));
        flatten(theme, base)
    }
}

impl ResolvedTheme {
    /// The theme as a plain TOML file that `parse_theme` reads back to the same merge: the
    /// metadata, the fonts, then a `[light]` and a `[dark]` section for each mode it has.
    /// `extends` is already flattened in, so it isn't written. The host persists its last good
    /// theme this way, and reading it back through the parser re-validates every value
    /// against today's key table and grammars, dropping whatever no longer passes.
    pub fn to_toml(&self) -> String {
        let mut out = String::new();
        for (key, value) in [
            ("name", &self.name),
            ("description", &self.description),
            ("author", &self.author),
        ] {
            if let Some(value) = value {
                let _ = writeln!(out, "{key} = {}", toml_string(value));
            }
        }
        let appearance = match self.appearance {
            Appearance::Light => "light",
            Appearance::Dark => "dark",
            Appearance::System => "system",
        };
        let _ = writeln!(out, "appearance = \"{appearance}\"");
        write_values(&mut out, &self.fonts);
        for (section, values) in [("light", &self.light), ("dark", &self.dark)] {
            if let Some(values) = values {
                let _ = writeln!(out, "\n[{section}]");
                write_values(&mut out, values);
            }
        }
        out
    }
}

fn write_values(out: &mut String, values: &ThemeValues) {
    for (key, value) in values {
        let value = match value {
            ThemeValue::Color(color) => toml_string(&color.to_hex()),
            ThemeValue::SystemAccent => toml_string("system"),
            ThemeValue::Font(stack) => toml_string(&stack.to_css()),
            ThemeValue::Integer(number) => number.to_string(),
        };
        let _ = writeln!(out, "{key} = {value}");
    }
}

/// A TOML basic string: quotes, backslashes, and control characters escaped.
fn toml_string(text: &str) -> String {
    let mut out = String::with_capacity(text.len() + 2);
    out.push('"');
    for c in text.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            c if c.is_control() => {
                let _ = write!(out, "\\u{:04X}", u32::from(c));
            }
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

fn flatten(theme: &ParsedTheme, base: Option<ResolvedTheme>) -> ResolvedTheme {
    let base = base.unwrap_or_default();
    let (top_fonts, top_colors): (Vec<_>, Vec<_>) = theme
        .top
        .iter()
        .partition(|(name, _)| theme_key(name).is_some_and(|key| key.group == KeyGroup::Font));

    // A mode is present when the file colors it (top-level colors, or its section,
    // even an empty one), when the file has no mode sections at all (a one-palette
    // theme, or a fonts-only one), or when the built-in it extends has it. So a file
    // with only `[light]` has no dark payload: the house look shows in dark mode.
    let no_sections = theme.light.is_none() && theme.dark.is_none();
    let mode = |section: &Option<ThemeValues>, base_mode: Option<ThemeValues>| {
        let own = !top_colors.is_empty() || section.is_some() || no_sections;
        if !own && base_mode.is_none() {
            return None;
        }
        let mut values = base_mode.unwrap_or_default();
        values.extend(top_colors.iter().map(|(name, value)| (**name, (*value).clone())));
        if let Some(section) = section {
            values.extend(section.iter().map(|(name, value)| (*name, value.clone())));
        }
        Some(values)
    };

    let mut fonts = base.fonts;
    fonts.extend(top_fonts.into_iter().map(|(name, value)| (*name, value.clone())));
    let metadata = &theme.metadata;
    ResolvedTheme {
        name: metadata.name.clone(),
        description: metadata.description.clone(),
        author: metadata.author.clone(),
        appearance: metadata.appearance.unwrap_or(base.appearance),
        extends: metadata.extends,
        light: mode(&theme.light, base.light),
        dark: mode(&theme.dark, base.dark),
        fonts,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::color::Rgba;
    use crate::parse::ThemeValue;

    fn resolved(source: &str) -> ResolvedTheme {
        ResolvedTheme::from(&parse_theme(source))
    }

    fn color(values: Option<&ThemeValues>, key: &str) -> Option<String> {
        match values?.get(key)? {
            ThemeValue::Color(c) => Some(c.to_hex()),
            other => panic!("{key} isn't a color: {other:?}"),
        }
    }

    #[test]
    fn top_level_applies_to_both_modes_and_sections_override_per_mode() {
        let theme = resolved(
            "text = \"#111111\"\nsurface = \"#222222\"\n[dark]\ntext = \"#eeeeee\"\n[light]\nborder = \"#333333\"\n",
        );
        assert_eq!(color(theme.light.as_ref(), "text").as_deref(), Some("#111111ff"));
        assert_eq!(color(theme.dark.as_ref(), "text").as_deref(), Some("#eeeeeeff"));
        assert_eq!(color(theme.dark.as_ref(), "surface").as_deref(), Some("#222222ff"));
        assert_eq!(color(theme.light.as_ref(), "border").as_deref(), Some("#333333ff"));
        assert_eq!(color(theme.dark.as_ref(), "border"), None);
    }

    #[test]
    fn a_one_mode_theme_has_no_payload_for_the_other_mode() {
        let theme = resolved("[light]\nbackground = \"#ffffff\"\n");
        assert!(theme.light.is_some());
        assert_eq!(theme.dark, None);
    }

    #[test]
    fn flat_and_fonts_only_themes_cover_both_modes() {
        let flat = resolved("accent = \"#4b8fe0\"");
        assert!(flat.light.is_some() && flat.dark.is_some());
        let fonts_only = resolved("pane-font = \"monospace\"");
        assert_eq!(fonts_only.light, Some(ThemeValues::new()));
        assert_eq!(fonts_only.dark, Some(ThemeValues::new()));
        assert!(fonts_only.fonts.contains_key("pane-font"));
        let empty = resolved("");
        assert!(empty.light.is_some() && empty.dark.is_some());
    }

    #[test]
    fn fonts_never_land_in_a_mode() {
        let theme = resolved("pane-font-size = 14\ntext = \"#000\"");
        assert_eq!(theme.fonts.get("pane-font-size"), Some(&ThemeValue::Integer(14)));
        assert!(!theme.light.as_ref().is_some_and(|l| l.contains_key("pane-font-size")));
    }

    #[test]
    fn extends_layers_the_built_in_under_the_file() {
        let theme = resolved("extends = \"retro-blue\"\nselection-text = \"#00ff00\"\npane-font-size = 16");
        let dark = theme.dark.as_ref();
        // The file wins where it speaks …
        assert_eq!(color(dark, "selection-text").as_deref(), Some("#00ff00ff"));
        assert_eq!(theme.fonts.get("pane-font-size"), Some(&ThemeValue::Integer(16)));
        // … and the built-in shows through everywhere else, metadata aside.
        assert_eq!(color(dark, "background").as_deref(), Some("#0000aaff"));
        assert!(theme.fonts.contains_key("pane-font"));
        assert_eq!(theme.appearance, Appearance::Dark);
        assert_eq!(theme.name, None);
        assert_eq!(theme.extends, Some(BuiltInTheme::RetroBlue));
    }

    #[test]
    fn the_files_top_level_beats_the_built_ins_sections() {
        let theme = resolved("extends = \"classic-gray\"\ncursor = \"#008000\"");
        assert_eq!(color(theme.light.as_ref(), "cursor").as_deref(), Some("#008000ff"));
        assert_eq!(color(theme.dark.as_ref(), "cursor").as_deref(), Some("#008000ff"));
        // Untouched keys keep the built-in's per-mode values.
        assert_eq!(color(theme.light.as_ref(), "surface").as_deref(), Some("#f0f0f0ff"));
        assert_eq!(color(theme.dark.as_ref(), "surface").as_deref(), Some("#2b2b2bff"));
    }

    #[test]
    fn a_files_section_beats_its_own_top_level_and_the_built_in() {
        let theme = resolved("extends = \"classic-gray\"\ntext = \"#010101\"\n[dark]\ntext = \"#fefefe\"");
        assert_eq!(color(theme.light.as_ref(), "text").as_deref(), Some("#010101ff"));
        assert_eq!(color(theme.dark.as_ref(), "text").as_deref(), Some("#fefefeff"));
    }

    #[test]
    fn appearance_comes_from_the_file_first() {
        let theme = resolved("extends = \"retro-blue\"\nappearance = \"light\"");
        assert_eq!(theme.appearance, Appearance::Light);
        assert_eq!(resolved("").appearance, Appearance::System);
    }

    /// `to_toml` reads back clean to the same merge, `extends` aside (it's flattened in).
    fn round_trips(source: &str) {
        let original = resolved(source);
        let rendered = original.to_toml();
        let reparsed = parse_theme(&rendered);
        assert!(reparsed.problems.is_empty(), "{:?}\n{rendered}", reparsed.problems);
        let expected = ResolvedTheme {
            extends: None,
            ..original
        };
        assert_eq!(ResolvedTheme::from(&reparsed), expected, "{rendered}");
    }

    #[test]
    fn to_toml_round_trips_every_shape() {
        round_trips("");
        round_trips("accent = \"#4b8fe0\"");
        round_trips("accent = \"system\"\ncursor = \"#00aaaa80\"");
        round_trips("[light]\nbackground = \"#fafafa\"");
        round_trips("[dark]\nbackground = \"#101010\"");
        round_trips("pane-font = \"'SF Mono', Menlo, monospace\"\npane-font-size = 14\npane-font-weight = 500");
        round_trips("name = \"Quote \\\" and \\\\ and \\t tab\"\nauthor = \"Ö 🎨\"\ndescription = \"x\"");
        round_trips("extends = \"retro-blue\"\nselection-text = \"#00ff00\"");
        for theme in BuiltInTheme::ALL {
            round_trips(theme.source());
        }
    }

    #[test]
    fn a_failed_key_is_absent_and_its_neighbours_apply() {
        let theme = resolved("background = \"#ff000080\"\ntext = \"#123456\"");
        assert_eq!(color(theme.light.as_ref(), "background"), None);
        assert_eq!(
            theme.light.as_ref().and_then(|l| l.get("text")),
            Some(&ThemeValue::Color(Rgba::from_rgb_hex(0x123456)))
        );
    }
}
