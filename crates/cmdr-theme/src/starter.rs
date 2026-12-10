//! The starter theme: a commented TOML file at the current values, for "Create starter
//! theme". Every public key is in it once per place it can go: the ones with a value of
//! their own active, the rest commented out at their house value, each with its doc line
//! the first time it shows. Its comments are user-facing copy (`docs/style-guide.md`).

use std::collections::BTreeMap;
use std::fmt::Write as _;

use crate::color::Rgba;
use crate::complete::{Mode, complete_mode, house_color};
use crate::font::FontFamily;
use crate::keys::{HouseDefault, KeyGroup, THEME_KEYS, ThemeKey};
use crate::parse::{Appearance, ThemeValue, ThemeValues};
use crate::resolve::ResolvedTheme;

const HEADER: &str = "\
#:schema https://getcmdr.com/theme.schema.json
# A Cmdr theme. Save the file and Cmdr repaints right away.
# A line starting with # is off: remove the # to set that key. Keys you leave out derive from the ones you set.
# Keys above [light] and [dark] apply in both modes; keys inside one apply in that mode only.
";

/// The name a starter file gets. The theme list adds the file name when two share one.
const STARTER_NAME: &str = "My theme";

/// A key's value as a starter line writes it.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Value {
    Color(Rgba),
    SystemAccent,
}

/// Renders the starter file at `theme`'s values, or the house look's when `None`.
pub fn starter_theme(theme: Option<&ResolvedTheme>) -> String {
    let house = ResolvedTheme {
        light: Some(ThemeValues::new()),
        dark: Some(ThemeValues::new()),
        ..ResolvedTheme::default()
    };
    let theme = theme.unwrap_or(&house);
    let active = |values: &Option<ThemeValues>, mode| values.as_ref().map(|values| active_colors(values, mode));
    let light = active(&theme.light, Mode::Light);
    let dark = active(&theme.dark, Mode::Dark);

    let mut out = Writer::default();
    out.text.push_str(HEADER);
    out.metadata(theme.appearance);
    out.fonts(&theme.fonts);

    match (light, dark) {
        // One palette for both modes: no sections, so both modes stay present.
        (Some(light), Some(dark)) if light == dark => {
            let mode = if theme.appearance == Appearance::Dark {
                Mode::Dark
            } else {
                Mode::Light
            };
            out.colors(&light, mode);
        }
        (light, dark) => {
            let shared: BTreeMap<_, _> = match (&light, &dark) {
                (Some(light), Some(dark)) => light
                    .iter()
                    .filter(|(key, value)| dark.get(*key) == Some(value))
                    .map(|(key, value)| (*key, value.clone()))
                    .collect(),
                _ => BTreeMap::new(),
            };
            out.active_only(&shared);
            for (section, mode, values) in [("light", Mode::Light, light), ("dark", Mode::Dark, dark)] {
                let Some(mut values) = values else { continue };
                values.retain(|key, _| !shared.contains_key(key));
                let _ = write!(out.text, "\n[{section}]\n");
                out.colors_except(&values, mode, &shared);
            }
        }
    }
    out.text
}

/// The colors a mode has of its own: the theme's plus the house core fill. Picks and
/// aliases stay out, so they keep following the keys they derive from.
fn active_colors(values: &ThemeValues, mode: Mode) -> BTreeMap<&'static str, Value> {
    let done = complete_mode(values, mode);
    let mut out: BTreeMap<_, _> = done.set.iter().map(|(k, v)| (*k, Value::Color(*v))).collect();
    if done.system_accent {
        out.insert("accent", Value::SystemAccent);
    }
    out
}

#[derive(Default)]
struct Writer {
    text: String,
    /// Keys whose doc line is already out.
    documented: Vec<&'static str>,
}

impl Writer {
    fn line(&mut self, key: &ThemeKey, value: &str, active: bool) {
        if !self.documented.contains(&key.name) {
            self.documented.push(key.name);
            let _ = writeln!(self.text, "\n# {}", key.doc);
        }
        let off = if active { "" } else { "# " };
        let _ = writeln!(self.text, "{off}{} = {value}", key.name);
    }

    fn metadata(&mut self, appearance: Appearance) {
        for key in THEME_KEYS.iter().filter(|k| k.group == KeyGroup::Metadata) {
            match key.name {
                "name" => self.line(key, &quoted(STARTER_NAME), true),
                "appearance" => match appearance {
                    Appearance::Light => self.line(key, "\"light\"", true),
                    Appearance::Dark => self.line(key, "\"dark\"", true),
                    Appearance::System => self.line(key, "\"system\"", false),
                },
                // The starter already holds every value, so starting from a built-in
                // would only layer it twice.
                "extends" => self.line(key, "\"retro-blue\"", false),
                _ => self.line(key, "\"\"", false),
            }
        }
    }

    fn fonts(&mut self, fonts: &ThemeValues) {
        for key in THEME_KEYS.iter().filter(|k| k.group == KeyGroup::Font) {
            match fonts.get(key.name) {
                Some(ThemeValue::Font(stack)) => self.line(key, &quoted(&font_stack(stack.families())), true),
                Some(ThemeValue::Integer(number)) => self.line(key, &number.to_string(), true),
                _ => self.line(key, &font_example(key), false),
            }
        }
    }

    /// Every color key, active where `values` has it, else commented at `mode`'s value.
    fn colors(&mut self, values: &BTreeMap<&'static str, Value>, mode: Mode) {
        self.colors_except(values, mode, &BTreeMap::new());
    }

    /// As `colors`, skipping the keys `elsewhere` already sets (the shared top level).
    fn colors_except(
        &mut self,
        values: &BTreeMap<&'static str, Value>,
        mode: Mode,
        elsewhere: &BTreeMap<&'static str, Value>,
    ) {
        for key in THEME_KEYS.iter().filter(|k| k.allowed_in_mode_sections()) {
            if elsewhere.contains_key(key.name) {
                continue;
            }
            match values.get(key.name) {
                Some(value) => self.line(key, &render(value), true),
                None => self.line(key, &render(&house_value(key, mode)), false),
            }
        }
    }

    /// Only the keys `values` has, all active (the shared top level of a two-mode file).
    fn active_only(&mut self, values: &BTreeMap<&'static str, Value>) {
        for key in THEME_KEYS.iter().filter(|k| k.allowed_in_mode_sections()) {
            if let Some(value) = values.get(key.name) {
                self.line(key, &render(value), true);
            }
        }
    }
}

/// A commented key's value: its house value in `mode`, `"system"` for the accent, and
/// the house text color for the unset cursor text.
fn house_value(key: &ThemeKey, mode: Mode) -> Value {
    match key.house {
        HouseDefault::AppColor { .. } => Value::SystemAccent,
        _ => Value::Color(
            house_color(key.name, mode)
                .or_else(|| house_color("text", mode))
                .unwrap_or(Rgba::from_rgb_hex(0)),
        ),
    }
}

fn render(value: &Value) -> String {
    match value {
        Value::SystemAccent => quoted("system"),
        Value::Color(color) if color.is_opaque() => quoted(&format!("#{:02x}{:02x}{:02x}", color.r, color.g, color.b)),
        Value::Color(color) => quoted(&color.to_hex()),
    }
}

/// A font stack with named families in single quotes, so the TOML string needs no escapes.
fn font_stack(families: &[FontFamily]) -> String {
    families
        .iter()
        .map(|family| match family {
            FontFamily::Generic(name) => name.clone(),
            FontFamily::Named(name) => format!("'{name}'"),
        })
        .collect::<Vec<_>>()
        .join(", ")
}

/// A commented font key's example: the platform looks set the stacks in CSS, so there's
/// no one house value to write.
fn font_example(key: &ThemeKey) -> String {
    match key.house {
        HouseDefault::Number(number) => number.to_string(),
        _ if key.name == "mono-font" => quoted("ui-monospace, monospace"),
        _ => quoted("system-ui, sans-serif"),
    }
}

/// A TOML basic string. The values here are ours or grammar-checked, so only `"` and `\`
/// could need escaping, and they're escaped anyway.
fn quoted(text: &str) -> String {
    format!("\"{}\"", text.replace('\\', "\\\\").replace('"', "\\\""))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{BuiltInTheme, ThemePayload, parse_theme};

    /// Renders the starter for `source` (or the house), parses it back, and checks it
    /// parses clean and completes to the same payload.
    fn round_trips(source: Option<&str>) -> String {
        let original = source.map(|source| ResolvedTheme::from(&parse_theme(source)));
        let starter = starter_theme(original.as_ref());
        let reparsed = parse_theme(&starter);
        assert!(reparsed.problems.is_empty(), "{:?}\n{starter}", reparsed.problems);

        let want = ThemePayload::from(original.as_ref().unwrap_or(&ResolvedTheme {
            light: Some(ThemeValues::new()),
            dark: Some(ThemeValues::new()),
            ..ResolvedTheme::default()
        }));
        let got = ThemePayload::from(&ResolvedTheme::from(&reparsed));
        assert_eq!(got, want, "{starter}");
        starter
    }

    #[test]
    fn the_house_starter_round_trips_with_mode_sections() {
        let starter = round_trips(None);
        assert!(starter.starts_with("#:schema https://getcmdr.com/theme.schema.json\n"));
        assert!(starter.contains("\n[light]\n") && starter.contains("\n[dark]\n"));
        assert!(starter.contains("\n# accent = \"system\"\n"));
        assert!(starter.contains("\nname = \"My theme\"\n"));
        assert!(starter.contains("\n# appearance = \"system\"\n"));
        // Core active, advanced commented, fonts commented.
        assert!(starter.contains("\nbackground = \"#ffffff\"\n"));
        assert!(starter.contains("\n# surface-raised = \"#e8e8e8\"\n"));
        assert!(starter.contains("\n# pane-font-size = 13\n"));
    }

    #[test]
    fn every_built_in_round_trips() {
        for built_in in BuiltInTheme::ALL {
            round_trips(Some(built_in.source()));
        }
        let retro = round_trips(Some(BuiltInTheme::RetroBlue.source()));
        assert!(retro.contains("\nappearance = \"dark\"\n"));
        assert!(retro.contains("\ndialog-background = \"#0000aa\"\n"));
        assert!(retro.contains("\npane-font = \"ui-monospace, 'SF Mono', 'Menlo', 'Consolas',"));
    }

    #[test]
    fn a_one_mode_theme_round_trips_as_one_mode() {
        let starter = round_trips(Some("[light]\nbackground = \"#fafafa\"\naccent = \"system\""));
        assert!(starter.contains("\n[light]\n") && !starter.contains("\n[dark]\n"));
        assert!(starter.contains("\naccent = \"system\"\n"));
    }

    #[test]
    fn extends_translucency_and_fonts_round_trip() {
        round_trips(Some(
            "extends = \"classic-gray\"\nhighlight = \"#ff000080\"\nfont = \"'Fira Sans', sans-serif\"\npane-font-weight = 500",
        ));
        round_trips(Some("accent = \"#4b8fe0\""));
    }

    #[test]
    fn every_public_key_shows_up() {
        let starter = starter_theme(None);
        for key in THEME_KEYS {
            assert!(
                starter.contains(&format!("\n{} = ", key.name)) || starter.contains(&format!("\n# {} = ", key.name)),
                "{} is missing",
                key.name
            );
        }
    }
}
