//! The payload: one theme, completed, as the frontend applies it and the contrast checker
//! seeds it. Per mode, every input as canonical `#rrggbbaa` under its `--theme-<name>`
//! name (without the prefix); fonts as canonical CSS values; plus what the parse said.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::complete::{CompletedMode, Mode, complete_mode};
use crate::parse::{Appearance, KeyStatus, ParsedTheme, ThemeValue};
use crate::problem::ThemeProblem;
use crate::resolve::ResolvedTheme;

/// A theme, completed and ready to paint.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct ThemePayload {
    /// The appearance the theme asks for. `light` / `dark` also decide which mode's
    /// payload applies, whatever the system scheme says.
    pub appearance: Appearance,
    /// Light mode. `None` when the theme has no light payload: that mode shows the house
    /// look, exactly as with no theme.
    pub light: Option<ModePayload>,
    /// Dark mode, as `light`.
    pub dark: Option<ModePayload>,
    /// Font keys the theme set, by key (`pane-font`), as CSS values: stacks re-quoted
    /// (`"SF Mono", monospace`), numbers in decimal (`pane-font-size` in px at 100%).
    pub fonts: BTreeMap<String, String>,
    /// Every key the file wrote and what became of it, in file order.
    pub statuses: Vec<KeyStatus>,
    /// Every problem, in file order.
    pub problems: Vec<ThemeProblem>,
}

/// One mode of a completed theme.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct ModePayload {
    /// Every input by name (`text-muted`, `danger-text`), each `#rrggbbaa`: the theme's
    /// colors, the house core it left out, and completion's picks. The frontend writes
    /// each as `--theme-<name>`. `accent` is here only when the theme names a color.
    pub inputs: BTreeMap<String, String>,
    /// `accent = "system"`: follow the OS accent whatever the App color setting says.
    pub system_accent: bool,
    /// The opaque native window fill, `#rrggbbaa`: `pane-background` over `background`.
    pub window_fill: String,
}

impl From<&CompletedMode> for ModePayload {
    fn from(mode: &CompletedMode) -> Self {
        Self {
            inputs: mode.inputs().map(|(k, v)| (k.to_owned(), v.to_hex())).collect(),
            system_accent: mode.system_accent,
            window_fill: mode.window_fill.to_hex(),
        }
    }
}

/// Completes a merged theme. Statuses and problems start empty: the host sets them from
/// the parse (`From<&ParsedTheme>` does it in one go).
impl From<&ResolvedTheme> for ThemePayload {
    fn from(theme: &ResolvedTheme) -> Self {
        let mode = |values: &Option<_>, mode| {
            values
                .as_ref()
                .map(|values| ModePayload::from(&complete_mode(values, mode)))
        };
        let fonts = theme
            .fonts
            .iter()
            .filter_map(|(key, value)| {
                let css = match value {
                    ThemeValue::Font(stack) => stack.to_css(),
                    ThemeValue::Integer(number) => number.to_string(),
                    ThemeValue::Color(_) | ThemeValue::SystemAccent => return None,
                };
                Some(((*key).to_owned(), css))
            })
            .collect();
        Self {
            appearance: theme.appearance,
            light: mode(&theme.light, Mode::Light),
            dark: mode(&theme.dark, Mode::Dark),
            fonts,
            statuses: Vec::new(),
            problems: Vec::new(),
        }
    }
}

/// Merges, completes, and carries the parse's statuses and problems along.
impl From<&ParsedTheme> for ThemePayload {
    fn from(parsed: &ParsedTheme) -> Self {
        Self {
            statuses: parsed.statuses.clone(),
            problems: parsed.problems.clone(),
            ..Self::from(&ResolvedTheme::from(parsed))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{BuiltInTheme, parse_theme};

    fn payload(source: &str) -> ThemePayload {
        ThemePayload::from(&parse_theme(source))
    }

    #[test]
    fn the_wire_shape_is_camel_case_with_canonical_values() {
        let json = serde_json::to_value(payload(
            "accent = \"system\"\npane-font = \"Menlo, monospace\"\npane-font-size = 14",
        ))
        .expect("serializes");
        let light = &json["light"];
        assert_eq!(light["systemAccent"], true);
        assert_eq!(light["windowFill"], "#ffffffff");
        assert_eq!(light["inputs"]["background"], "#ffffffff");
        assert!(light["inputs"].get("accent").is_none());
        assert_eq!(json["fonts"]["pane-font"], "\"Menlo\", monospace");
        assert_eq!(json["fonts"]["pane-font-size"], "14");
        assert_eq!(json["appearance"], "system");
    }

    #[test]
    fn a_one_mode_theme_has_no_payload_for_the_other_mode() {
        let theme = payload("[light]\nbackground = \"#fafafa\"");
        assert!(theme.light.is_some());
        assert_eq!(theme.dark, None);
    }

    #[test]
    fn statuses_and_problems_come_from_the_parse() {
        let theme = payload("text = \"#zzz\"\nsurface = \"#222\"");
        assert_eq!(theme.problems.len(), 1);
        assert_eq!(theme.statuses.len(), 2);
        // The failed key derives (house fill); the good one applies.
        let light = theme.light.expect("a light payload");
        assert_eq!(light.inputs["text"], "#262626ff");
        assert_eq!(light.inputs["surface"], "#222222ff");
    }

    #[test]
    fn built_ins_complete_with_their_own_values_on_top() {
        let retro = ThemePayload::from(&parse_theme(BuiltInTheme::RetroBlue.source()));
        let dark = retro.dark.expect("retro blue paints dark");
        assert_eq!(dark.inputs["background"], "#0000aaff");
        assert_eq!(dark.inputs["accent"], "#00aaaaff");
        assert_eq!(dark.window_fill, "#0000aaff");
        assert!(retro.problems.is_empty());
    }
}
